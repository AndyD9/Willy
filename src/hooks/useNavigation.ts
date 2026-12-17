import { useEffect, useRef, useState } from "react";
import { ASSISTANT_PROJECT, type Project, type Session, type Space } from "../api";
import type { SessionFilter } from "../components/SessionsColumn";
import type { SettingsTab } from "../components/SettingsPage";

/** Clé du stockage local qui garde la partie affichée. */
const SPACE_KEY = "willy.space";
/** Sections des réglages ouvertes depuis Outils, dans la barre latérale. */
const TOOL_TABS: SettingsTab[] = ["skills", "mcp", "cli"];

interface Options {
  projects: Project[];
  sessions: Record<string, Session[]>;
  active: Session | null;
  setActive: (s: Session | null) => void;
  selectSession: (s: Session) => Promise<void>;
  newSession: (projectId: string) => Promise<Session | undefined>;
  roomOf: (projectId: string) => Promise<Session | undefined>;
  addProject: () => Promise<void>;
  /** La machine de l'Assistant peut tourner ici ; inconnu tant que le cœur n'a pas répondu. */
  assistantSupported: boolean | undefined;
}

export type Navigation = ReturnType<typeof useNavigation>;

/** Où l'on est : accueil, sessions ou réglages, dans la partie Code ou Assistant, sur quel dossier. */
export function useNavigation({ projects, sessions, active, setActive, selectSession, newSession, roomOf, addProject, assistantSupported }: Options) {
  /** La page des réglages est affichée à la place de la session. */
  const [showSettings, setShowSettings] = useState(false);
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("models");
  /** L'accueil est affiché par-dessus la page Sessions (qui reste montée dessous). */
  const [home, setHome] = useState(true);
  /** Dossier du filtre « Ce dossier » de la liste des sessions. */
  const [folder, setFolder] = useState<string | null>(null);
  const [filter, setFilter] = useState<SessionFilter>("all");
  /** Partie affichée (Assistant ou Code), gardée d'un lancement à l'autre. */
  // Code par défaut : c'est la partie que connaissent ceux qui avaient Willy avant l'Assistant.
  const [space, setSpaceState] = useState<Space>(() => (localStorage.getItem(SPACE_KEY) === "assistant" ? "assistant" : "code"));
  /** Dernière session ouverte dans chaque partie, rouverte en y revenant. */
  const lastIn = useRef<Record<Space, string | null>>({ assistant: null, code: null });

  function setSpace(next: Space) {
    setSpaceState(next);
    localStorage.setItem(SPACE_KEY, next);
  }

  /** Passe dans l'autre partie, sur la dernière session qu'on y avait ouverte. */
  function switchSpace(next: Space) {
    if (next === space) return;
    setShowSettings(false);
    setSpace(next);
    const id = lastIn.current[next];
    const back = id ? Object.values(sessions).flat().find((s) => s.id === id) : undefined;
    if (back) selectSession(back);
    else setActive(null);
  }

  function newChat() {
    newSession(ASSISTANT_PROJECT);
  }

  function openNewSession() {
    if (space === "assistant") return newChat();
    const open = active?.project_id === ASSISTANT_PROJECT ? null : active?.project_id;
    const pid = folder ?? open ?? projects[0]?.id;
    if (pid) newSession(pid);
    else addProject();
  }

  /** Ouvre une session depuis une liste, en quittant l'accueil (même si c'est déjà la session ouverte). */
  async function openSession(s: Session) {
    setShowSettings(false);
    await selectSession(s);
    setHome(false);
  }

  async function openRoom(projectId: string) {
    const room = await roomOf(projectId);
    if (room) await openSession(room);
  }

  /** Ouvre la conversation d'un objectif de l'Assistant. */
  function openObjective(sessionId: string) {
    const s = (sessions[ASSISTANT_PROJECT] ?? []).find((x) => x.id === sessionId);
    if (s) selectSession(s);
  }

  /** Page Sessions, dans la partie donnée, filtrée sur un dossier ou non. */
  function showSessions(next: Space, onFolder: string | null = null) {
    setShowSettings(false);
    if (next !== space) switchSpace(next);
    if (next === "code") {
      if (onFolder) setFolder(onFolder);
      setFilter(onFolder ? "folder" : "all");
    }
    setHome(false);
  }

  /** Ouvre les réglages sur cette section (depuis Outils, l'accueil…). */
  function openSettingsAt(tab: SettingsTab) {
    setSettingsTab(tab);
    setShowSettings(true);
  }

  // Une session ouverte par un autre chemin (palette, comparaison…) passe devant les réglages et
  // l'accueil, et amène dans sa partie et sur son dossier.
  useEffect(() => {
    setShowSettings(false);
    if (!active) return;
    setHome(false);
    const in_ = active.project_id === ASSISTANT_PROJECT ? "assistant" : "code";
    lastIn.current[in_] = active.id;
    if (in_ !== space) setSpace(in_);
    if (in_ === "code") setFolder(active.project_id);
  }, [active?.id]);

  useEffect(() => {
    if (assistantSupported === false && space === "assistant") setSpace("code");
  }, [assistantSupported]);

  return {
    page: showSettings ? ("settings" as const) : home ? ("home" as const) : ("sessions" as const),
    settingsTab,
    setSettingsTab,
    openSettings: () => setShowSettings(true),
    closeSettings: () => setShowSettings(false),
    openSettingsAt,
    /** Rouvre la dernière section des réglages, sauf si c'était un outil. */
    reopenSettings: () => openSettingsAt(TOOL_TABS.includes(settingsTab) ? "models" : settingsTab),
    goHome() {
      setShowSettings(false);
      setHome(true);
    },
    space,
    folder,
    filter,
    folderName: projects.find((p) => p.id === folder)?.name,
    showSessions,
    newChat,
    openNewSession,
    openSession,
    openRoom,
    openObjective,
  };
}
