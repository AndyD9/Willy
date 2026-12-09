import { useEffect, useRef, type Dispatch, type RefObject, type SetStateAction } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, type AgentInfo, type EventEnvelope, type Session } from "../api";
import { applyEvent, fromStored, lastUserBlock, type SessionView } from "../blocks";
import { notify, projectsOf, queueDraft, sessionTitle, speakerName, turnSummary, type Draft } from "../appHelpers";

interface Options {
  views: RefObject<Map<string, SessionView>>;
  rerender: () => void;
  sessionsRef: RefObject<Record<string, Session[]>>;
  agentsRef: RefObject<AgentInfo[]>;
  activeRef: RefObject<Session | null>;
  setUnread: Dispatch<SetStateAction<Set<string>>>;
  refreshSessions: (projectId: string) => Promise<void>;
  refreshChanges: (sessionId: string) => void;
  showError: (title: string, e: unknown) => Promise<void>;
}

/**
 * Échanges avec l'agent : écoute de ses événements (appliqués aux vues, notifications, sessions
 * non lues), envoi des messages avec leur file d'attente pendant un tour, commandes et retour
 * en arrière.
 */
export function useAgentEvents({
  views,
  rerender,
  sessionsRef,
  agentsRef,
  activeRef,
  setUnread,
  refreshSessions,
  refreshChanges,
  showError,
}: Options) {
  /** Message mis en file pendant un tour, envoyé à la fin de celui-ci. */
  const queued = useRef(new Map<string, Draft>());

  /** Envoie un message ; pendant un tour, le met en file (fusionné avec celui déjà en file). */
  async function sendTo(sessionId: string, text: string, attachments: string[]) {
    const view = views.current.get(sessionId);
    if (!view) return;
    if (view.running) {
      queued.current.set(sessionId, queueDraft(queued.current.get(sessionId), text, attachments));
      rerender();
      return;
    }
    view.blocks.push({ kind: "user", text, attachments });
    view.running = true;
    view.activity = { phase: "prompt", since: Date.now(), chars: 0, sub: false };
    rerender();
    try {
      await api.sendMessage(sessionId, text, attachments);
    } catch (e) {
      view.running = false;
      view.activity = null;
      view.blocks.push({ kind: "error", message: String(e), agent: view.agent });
      rerender();
    }
  }
  // L'écouteur, posé une seule fois, envoie le message en file avec la version la plus récente.
  const sendToRef = useRef(sendTo);
  sendToRef.current = sendTo;

  useEffect(() => {
    const un = listen<EventEnvelope>("agent", ({ payload }) => {
      const view = views.current.get(payload.session_id);
      if (!view) return;
      applyEvent(view, payload);
      rerender();
      const ev = payload.event;
      const title = () => sessionTitle(sessionsRef.current, payload.session_id);
      const who = () => speakerName(sessionsRef.current, agentsRef.current, payload.session_id);
      if (ev.type === "permission_request" && !document.hasFocus()) {
        notify(`${who()} attend ton accord`, `${title()} : ${ev.title}`);
      }
      if (ev.type === "turn_end") {
        const next = queued.current.get(payload.session_id);
        if (next) {
          queued.current.delete(payload.session_id);
          sendToRef.current(payload.session_id, next.text, next.attachments);
        } else {
          if (!document.hasFocus()) notify(`${who()} a terminé · ${title()}`, turnSummary(view.blocks));
          if (!document.hasFocus() || activeRef.current?.id !== payload.session_id)
            setUnread((u) => new Set(u).add(payload.session_id));
        }
      }
      if (ev.type === "title") {
        for (const pid of projectsOf(sessionsRef.current, payload.session_id)) refreshSessions(pid);
      }
      if (ev.type === "turn_end") {
        if (payload.session_id === activeRef.current?.id) refreshChanges(payload.session_id);
        for (const pid of projectsOf(sessionsRef.current, payload.session_id)) refreshSessions(pid);
      }
    });
    return () => {
      un.then((f) => f());
    };
  }, [views, rerender, sessionsRef, agentsRef, activeRef, setUnread, refreshSessions, refreshChanges]);

  // Le superviseur agit sans passer par l'interface : session créée ou mode changé (liste des
  // sessions du projet à relire), retour en arrière (fil à relire).
  useEffect(() => {
    const unSessions = listen<string>("sessions", ({ payload }) => {
      if (payload) refreshSessions(payload);
    });
    const unReload = listen<string>("session-reload", async ({ payload }) => {
      if (!views.current.has(payload)) return;
      views.current.set(payload, fromStored(await api.getSessionData(payload)));
      rerender();
    });
    return () => {
      unSessions.then((f) => f());
      unReload.then((f) => f());
    };
  }, [views, rerender, refreshSessions]);

  /** `/compact` ou `/plan …` dans la session. */
  async function runCommand(sessionId: string, command: string) {
    const view = views.current.get(sessionId)!;
    const plan = command.startsWith("/plan ") ? command.slice(6).trim() : null;
    if (command !== "/compact" && !plan) return;
    if (plan) view.blocks.push({ kind: "user", text: plan, attachments: [] });
    view.running = true;
    view.activity = { phase: command === "/compact" ? "compacting" : "prompt", since: Date.now(), chars: 0, sub: false };
    rerender();
    try {
      if (plan) await api.planTask(sessionId, plan);
      else await api.compactSession(sessionId);
    } catch (e) {
      view.running = false;
      view.blocks.push({ kind: "error", message: String(e) });
      rerender();
    }
  }

  /** Recharge le fil d'une session depuis la base (après un retour en arrière). */
  async function reloadView(sessionId: string) {
    views.current.set(sessionId, fromStored(await api.getSessionData(sessionId)));
    rerender();
  }

  /** Retire le dernier message et sa suite, puis envoie `replacement` (ou le même message). */
  async function rewindAndSend(sessionId: string, replacement?: Draft) {
    const v = views.current.get(sessionId);
    const last = v ? lastUserBlock(v.blocks) : null;
    if (!last) return;
    try {
      // Le serveur ne retire le message que s'il est bien le dernier enregistré (un envoi refusé
      // d'emblée ne l'est pas : rien à retirer, on renvoie simplement).
      await api.rewindSession(sessionId, last.text);
    } catch (e) {
      showError("Impossible de revenir en arrière", e);
      return;
    }
    await reloadView(sessionId);
    const msg = replacement ?? { text: last.text, attachments: last.attachments };
    await sendTo(sessionId, msg.text, msg.attachments);
  }

  function cancelQueued(sessionId: string) {
    queued.current.delete(sessionId);
    rerender();
  }

  return { queued, sendTo, runCommand, rewindAndSend, cancelQueued };
}
