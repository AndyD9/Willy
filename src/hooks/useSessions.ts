import { useCallback, useEffect, useMemo, useRef, useState, type RefObject } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api, ASSISTANT_PROJECT, type Draft, type KeptCopy, type Project, type Session } from "../api";
import type { Lead } from "../bots";
import { homePath } from "../appHelpers";
import { emptyView, startTurn, type SessionView } from "../blocks";
import type { ConfirmOptions } from "../components/Confirm";
import { keptCopies } from "../components/KeptCopies";
import type { SessionViews } from "../sessionViews";

interface Options {
  views: RefObject<Map<string, SessionView>>;
  threads: SessionViews;
  ask: (o: ConfirmOptions) => Promise<boolean>;
  showError: (title: string, e: unknown) => Promise<void>;
  /** Appelé quand on ouvre une autre session ou qu'on en crée une : la modification en cours est abandonnée. */
  onSwitch: () => void;
}

/** Projets, sessions, session ouverte et sessions non lues ; création, suppression, renommage. */
export function useSessions({ views, threads, ask, showError, onSwitch }: Options) {
  /** Les dossiers, puis les sessions sans dossier (`Project.loose`), comme le cœur les liste. */
  const [listed, setProjects] = useState<Project[]>([]);
  /** Les dossiers ; à part, le projet caché de chaque session sans dossier. */
  const [projects, loose] = useMemo(() => [listed.filter((p) => !p.loose), listed.filter((p) => p.loose)], [listed]);
  /** Projet caché des conversations de l'Assistant ; ses sessions sont dans `sessions` sous son id. */
  const [assistant, setAssistant] = useState<Project | null>(null);
  const [sessions, setSessions] = useState<Record<string, Session[]>>({});
  const [active, setActive] = useState<Session | null>(null);
  /** Session dont le titre est en cours de modification dans la barre latérale. */
  const [renaming, setRenaming] = useState<string | null>(null);
  /** Sessions qui ont fini un tour pas encore vu. */
  const [unread, setUnread] = useState<Set<string>>(new Set());

  const sessionsRef = useRef(sessions);
  sessionsRef.current = sessions;
  const activeRef = useRef(active);
  activeRef.current = active;

  const refreshSessions = useCallback(async (projectId: string) => {
    const list = await api.listSessions(projectId);
    setSessions((cur) => ({ ...cur, [projectId]: list }));
    setActive((cur) => (cur ? (list.find((s) => s.id === cur.id) ?? cur) : cur));
  }, []);

  /** Chargement initial des projets et de leurs sessions, et des conversations de l'Assistant. */
  async function loadProjects() {
    const [ps, a] = await Promise.all([api.listProjects(), api.assistantProject()]);
    setProjects(ps);
    setAssistant(a);
    const all: Record<string, Session[]> = {};
    for (const p of [...ps, a]) all[p.id] = await api.listSessions(p.id);
    setSessions(all);
    // Fenêtre rechargée en plein travail : les sessions qui tournent, et celles qui attendent un accord.
    for (const id of await api.runningSessions()) threads.open(id).catch(() => {});
  }

  // Retour sur la fenêtre : la session ouverte est vue.
  useEffect(() => {
    const onFocus = () => {
      const id = activeRef.current?.id;
      if (id) setUnread((u) => (u.has(id) ? new Set([...u].filter((x) => x !== id)) : u));
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, []);

  /** Compte les sessions demandées : celle qui finit de se lire après un autre clic ne prend pas sa place. */
  const asked = useRef(0);

  /** Ouvre la session ; faux si elle n'a pas pu l'être, ou si une autre a été demandée entre-temps. */
  async function selectSession(s: Session) {
    const turn = ++asked.current;
    try {
      await threads.open(s.id);
    } catch (e) {
      if (turn === asked.current) showError(`Impossible d'ouvrir « ${s.title} »`, e);
      return false;
    }
    if (turn !== asked.current) return false;
    if (s.id !== active?.id) onSwitch();
    setUnread((u) => (u.has(s.id) ? new Set([...u].filter((x) => x !== s.id)) : u));
    setActive(s);
    return true;
  }

  async function addProject() {
    const dir = await open({ directory: true, multiple: false });
    if (!dir || Array.isArray(dir)) return;
    try {
      const p = await api.addProject(dir);
      setProjects(await api.listProjects());
      await newSession(p.id);
    } catch (e) {
      showError("Impossible d'ajouter ce dossier", e);
    }
  }

  async function removeProject(p: Project) {
    const isolated = (sessionsRef.current[p.id] ?? []).some((s) => s.worktree);
    const ok = await ask({
      title: `Retirer « ${p.name} » de Willy ?`,
      message:
        "Ses sessions seront supprimées. Les fichiers du dossier ne sont pas touchés." +
        (isolated ? " Les copies de travail des sessions isolées sont effacées, sauf celles qui ont du travail non commité. Leurs branches sont conservées." : ""),
      confirmLabel: "Retirer",
      danger: true,
    });
    if (!ok) return;
    let kept: KeptCopy[];
    try {
      kept = await api.removeProject(p.id);
    } catch (e) {
      showError(`Impossible de retirer « ${p.name} »`, e);
      return;
    }
    setProjects((ps) => ps.filter((x) => x.id !== p.id));
    const gone = sessionsRef.current[p.id] ?? [];
    gone.forEach(forget);
    setUnread((u) => new Set([...u].filter((id) => !gone.some((s) => s.id === id))));
    setSessions(({ [p.id]: _, ...rest }) => rest);
    if (activeRef.current?.project_id === p.id) setActive(null);
    if (kept.length) await ask({ title: kept.length > 1 ? "Copies de travail gardées" : "Copie de travail gardée", message: keptCopies(kept), alert: true });
  }

  /** Ce que la fenêtre gardait d'une session supprimée. */
  function forget(s: Session) {
    // Les terminaux sont chargés à la demande (src/lazy.tsx) : leur module vient avec eux.
    void import("../components/TerminalPanel").then((m) => m.disposeTerminal(s.id));
    void import("../components/AgentTerminal").then((m) => m.disposeAgentTerminal(s.id));
    views.current.delete(s.id);
  }

  /** `lead` : qui la mène, au lieu du bot par défaut. */
  function newSession(projectId: string, isolated = false, lead: Lead | null = null) {
    return opened(() => api.createSession(projectId, isolated, lead && "bot" in lead ? lead.bot : null), lead);
  }

  /** Une session sans dossier : Willy lui en crée un. `lead` : comme pour `newSession`. */
  function newLooseSession(lead: Lead | null = null) {
    return opened(async () => {
      const s = await api.createLooseSession(lead && "bot" in lead ? lead.bot : null);
      setProjects(await api.listProjects());
      return s;
    }, lead);
  }

  /** Crée la session (`create`) et l'ouvre, vide ; un agent en terminal la mène si `lead` le dit. */
  async function opened(create: () => Promise<Session>, lead: Lead | null) {
    let s: Session;
    try {
      s = await create();
      if (lead && "agent" in lead) s = await api.setSessionAgent(s.id, lead.agent);
    } catch (e) {
      showError("Impossible de créer la session", e);
      return;
    }
    views.current.set(s.id, emptyView());
    await refreshSessions(s.project_id);
    asked.current++;
    onSwitch();
    setActive(s);
    return s;
  }

  /** Range la session sans dossier dans Dossiers : son dossier devient un dossier comme les autres. Vrai si c'est fait. */
  async function keepLoose(s: Session) {
    try {
      await api.keepLooseProject(s.project_id);
      setProjects(await api.listProjects());
      return true;
    } catch (e) {
      showError(`Impossible de ranger « ${s.title} » dans Dossiers`, e);
      return false;
    }
  }

  /** Le salon du projet, créé s'il n'a jamais été ouvert. */
  async function roomOf(projectId: string) {
    try {
      const room = await api.openRoom(projectId);
      await refreshSessions(projectId);
      return room;
    } catch (e) {
      showError("Impossible d'ouvrir le salon", e);
    }
  }

  /** Efface le salon et en ouvre un neuf. */
  async function resetRoom(room: Session) {
    const ok = await ask({
      title: "Repartir d'un salon vide ?",
      message: "La conversation et les sessions proposées sont effacées. Celles que tu as lancées restent.",
      confirmLabel: "Vider le salon",
      danger: true,
    });
    if (!ok) return;
    try {
      await dropSession(room);
    } catch (e) {
      showError("Impossible de vider le salon", e);
      return;
    }
    const fresh = await roomOf(room.project_id);
    if (!fresh) return;
    // Le superviseur garde son rôle, s'il est encore là.
    const { overseer } = room;
    const kept = overseer && fresh.bots.includes(overseer.bot) && (await api.setOverseer(fresh.id, overseer).catch(() => null));
    await selectSession(kept || fresh);
  }

  async function deleteSession(s: Session) {
    const own = loose.find((p) => p.id === s.project_id);
    const ok = await ask({
      title: `Supprimer « ${s.title} » ?`,
      message: s.project_id === ASSISTANT_PROJECT
        ? "La conversation est effacée."
        : own
        ? `La conversation est effacée. Son dossier, ${homePath(own.path)}, est supprimé s'il est vide : les fichiers écrits dedans restent.`
        : s.worktree
        ? `La conversation est effacée et le dossier de travail de cette session isolée est supprimé, avec les modifications non commitées. La branche ${s.branch} est conservée.`
        : "La conversation est effacée. Les fichiers du dossier ne sont pas touchés.",
      confirmLabel: "Supprimer",
      danger: true,
    });
    if (!ok) return;
    await dropSession(s).catch((e) => showError("Impossible de supprimer la session", e));
  }

  /** Supprime la session sans poser de question. */
  async function dropSession(s: Session) {
    await api.deleteSession(s.id);
    forget(s);
    if (activeRef.current?.id === s.id) setActive(null);
    // Une session sans dossier emporte son projet caché.
    if (loose.some((p) => p.id === s.project_id)) {
      setProjects(await api.listProjects());
      setSessions(({ [s.project_id]: _, ...rest }) => rest);
    } else await refreshSessions(s.project_id);
  }

  /**
   * Une demande vient de partir chez plusieurs bots (`batch`, une session chacun) depuis la
   * session vide `replaced` : celle-ci disparaît, et la première du lot s'ouvre. Chaque fil
   * commence comme après un envoi ordinaire : la demande, et le tour en cours.
   */
  async function adoptBatch(batch: Session[], replaced: Session, first: Draft) {
    for (const s of batch) {
      const view = await threads.open(s.id);
      // La demande s'affiche sans attendre d'être enregistrée.
      if (view.running && view.blocks.length === 0) startTurn(view, first);
    }
    await dropSession(replaced);
    onSwitch();
    setActive(batch[0]);
  }

  async function renameSession(s: Session, title: string | null) {
    setRenaming(null);
    if (!title) return;
    try {
      await api.renameSession(s.id, title);
    } catch (e) {
      showError("Impossible de renommer la session", e);
      return;
    }
    await refreshSessions(s.project_id);
  }

  return {
    projects,
    loose,
    assistant,
    sessions,
    sessionsRef,
    active,
    activeRef,
    setActive,
    renaming,
    setRenaming,
    unread,
    setUnread,
    loadProjects,
    refreshSessions,
    selectSession,
    addProject,
    removeProject,
    newSession,
    newLooseSession,
    keepLoose,
    roomOf,
    resetRoom,
    deleteSession,
    dropSession,
    adoptBatch,
    renameSession,
  };
}
