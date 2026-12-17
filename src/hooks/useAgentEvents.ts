import { useEffect, useRef, type Dispatch, type RefObject, type SetStateAction } from "react";
import { api, type Draft, type EventEnvelope, type Session } from "../api";
import { notify, projectsOf, restoredNote, sessionTitle, turnEnded, turnSummary } from "../appHelpers";
import { follow } from "../backend";
import { lastUserBlock, startTurn, type SessionView, type UserBlock } from "../blocks";
import type { SessionViews } from "../sessionViews";

interface Options {
  views: RefObject<Map<string, SessionView>>;
  threads: SessionViews;
  rerender: () => void;
  sessionsRef: RefObject<Record<string, Session[]>>;
  /** De qui vient un événement de cette session (`bot` : celui qu'il porte). */
  nameOf: RefObject<(sessionId: string, bot: string | undefined) => string>;
  activeRef: RefObject<Session | null>;
  setUnread: Dispatch<SetStateAction<Set<string>>>;
  refreshSessions: (projectId: string) => Promise<void>;
  refreshChanges: (sessionId: string) => void;
  showError: (title: string, e: unknown) => Promise<void>;
}

/**
 * Échanges avec l'agent : écoute de ses événements (appliqués aux vues, notifications, sessions
 * non lues), envoi des messages, commandes et retour en arrière.
 */
export function useAgentEvents({
  views,
  threads,
  rerender,
  sessionsRef,
  nameOf,
  activeRef,
  setUnread,
  refreshSessions,
  refreshChanges,
  showError,
}: Options) {
  /** Retours en arrière demandés ici, dont le signal « session-reload » reste à venir. */
  const rewinding = useRef(new Map<string, number>());
  const countRewind = (sessionId: string, by: 1 | -1) =>
    rewinding.current.set(sessionId, Math.max(0, (rewinding.current.get(sessionId) ?? 0) + by));

  /** Envoie un message. Pendant un tour, le cœur le garde pour la fin de celui-ci et l'annonce. */
  async function sendTo(sessionId: string, text: string, attachments: string[]) {
    const view = views.current.get(sessionId);
    if (!view) return;
    const message = { text, attachments, sent_id: crypto.randomUUID() };
    const shown = !view.running;
    if (shown) startTurn(view, message);
    rerender();
    try {
      const started = await api.sendMessage(sessionId, message);
      // Un tour venait de commencer, lancé d'ailleurs : le message attend avec les autres.
      const v = views.current.get(sessionId);
      if (!started && shown && v) v.blocks = v.blocks.filter((b) => b.kind !== "user" || b.sentId !== message.sent_id);
    } catch (e) {
      fail(sessionId, e, shown);
    }
    rerender();
  }

  /** L'action n'a pas pu partir : la raison va dans le fil. `ended` : le tour affiché n'a pas eu lieu. */
  function fail(sessionId: string, e: unknown, ended = true) {
    const view = views.current.get(sessionId);
    if (!view) return;
    if (ended) {
      view.running = false;
      view.activity = null;
    }
    view.blocks.push({ kind: "error", message: String(e) });
    rerender();
  }

  useEffect(
    () =>
      follow<EventEnvelope>("agent", (env) => {
        const { session_id: id, event: ev } = env;
        const projects = () => projectsOf(sessionsRef.current, id);
        /** Ce qui vient d'arriver n'est pas sous les yeux de l'utilisateur. */
        const markUnread = () => {
          if (!document.hasFocus() || activeRef.current?.id !== id) setUnread((u) => new Set(u).add(id));
        };
        threads.receive(env, (view) => {
          const title = () => sessionTitle(sessionsRef.current, id);
          const who = () => nameOf.current(id, env.bot);
          if (ev.type === "permission_request" && !document.hasFocus()) {
            notify(`${who()} attend ton accord`, `${title()} : ${ev.title}`);
          }
          if (ev.type === "turn_end" && !ev.next && !view.quiet) {
            if (!document.hasFocus()) notify(`${turnEnded(who(), ev.outcome)} · ${title()}`, turnSummary(view.blocks));
            markUnread();
          }
        });
        // Des nouvelles d'une session, dans le salon : la session a déjà prévenu de sa fin.
        if (ev.type === "report") markUnread();
        if (ev.type === "turn_end" && id === activeRef.current?.id) refreshChanges(id);
        if (ev.type === "title" || ev.type === "turn_end") for (const pid of projects()) refreshSessions(pid);
      }),
    [threads, sessionsRef, nameOf, activeRef, setUnread, refreshSessions, refreshChanges],
  );

  // Ce qui a changé sans passer par cette fenêtre : session créée, renommée, changée de mode
  // (liste des sessions du projet à relire), retour en arrière (fil à relire).
  useEffect(() => {
    const stopSessions = follow("sessions", (projectId) => {
      if (projectId) refreshSessions(projectId);
    });
    const stopReload = follow("session-reload", (id) => {
      if (rewinding.current.get(id)) return void countRewind(id, -1);
      if (views.current.has(id)) threads.reload(id).catch(() => {});
    });
    return () => {
      stopSessions();
      stopReload();
    };
  }, [views, threads, refreshSessions]);

  /** `/compact` ou `/plan …` dans la session. */
  async function runCommand(sessionId: string, command: string) {
    const view = views.current.get(sessionId)!;
    const plan = command.startsWith("/plan ") ? command.slice(6).trim() : null;
    if (command !== "/compact" && !plan) return;
    const message = { text: plan ?? "", attachments: [], sent_id: crypto.randomUUID() };
    if (plan) startTurn(view, message);
    else compacting(view);
    rerender();
    try {
      if (plan) await api.planTask(sessionId, message);
      else await api.compactSession(sessionId);
    } catch (e) {
      fail(sessionId, e);
    }
  }

  /** Un résumé commence, sans attendre que le cœur l'annonce. */
  function compacting(view: SessionView) {
    view.running = true;
    view.activity = { phase: "compacting", since: Date.now(), chars: 0, sub: false };
  }

  /**
   * Retire un message de l'utilisateur et sa suite, puis envoie `replacement` (ou le même message).
   * `from` : le message visé, le nombre de messages envoyés après lui, et s'il faut remettre dans
   * leur état d'avant les fichiers écrits depuis ; par défaut, le dernier message, sans les fichiers.
   */
  async function rewindAndSend(sessionId: string, replacement?: Draft, from?: { block: UserBlock; back: number; restore: boolean }) {
    const v = views.current.get(sessionId);
    const block = from?.block ?? (v ? lastUserBlock(v.blocks) : null);
    if (!block) return;
    const back = from?.back ?? 0;
    countRewind(sessionId, 1);
    try {
      // Le serveur ne retire le message que s'il est bien celui enregistré à cette place. Pour le
      // dernier, un envoi refusé d'emblée ne l'est pas : rien à retirer, on renvoie simplement.
      const removed = await api.rewindSession(sessionId, block.text, back, from?.restore).catch((e) => {
        countRewind(sessionId, -1);
        throw e;
      });
      if (!removed) countRewind(sessionId, -1);
      if (!removed && back > 0) throw "Ce message n'est plus à cette place dans la conversation enregistrée.";
      await threads.reload(sessionId);
      const note = restoredNote(removed?.restored ?? [], removed?.not_restored ?? []);
      if (note) views.current.get(sessionId)?.blocks.push({ kind: "notice", message: note });
    } catch (e) {
      showError("Impossible de revenir en arrière", e);
      await threads.reload(sessionId);
      return;
    }
    const msg = replacement ?? { text: block.text, attachments: block.attachments };
    await sendTo(sessionId, msg.text, msg.attachments);
  }

  /**
   * Résume la session et renvoie sa suite, une session neuve qui part de ce résumé. Rien si le
   * résumé a échoué : l'erreur est dans le fil.
   */
  async function continueIn(sessionId: string) {
    const view = views.current.get(sessionId);
    if (!view || view.running) return null;
    compacting(view);
    rerender();
    try {
      return await api.continueSession(sessionId);
    } catch (e) {
      fail(sessionId, e);
      return null;
    }
  }

  return { sendTo, runCommand, rewindAndSend, continueIn };
}
