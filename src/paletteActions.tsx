// Les actions de la palette de commandes (⌘K), selon ce qui est ouvert.
import type { Project, Space } from "./api";
import type { Lead, LeadChoice } from "./bots";
import { MOD } from "./components/Kbd";
import type { PaletteAction } from "./components/CommandPalette";
import { Book, Branch, Chat as ChatIcon, Clock, Diff, Folder, Frames, Gear, ListCheck, Pencil, Plus, Refresh, Stop, Terminal as TermIcon } from "./components/icons";
import type { OpenSession } from "./openSession";
import { BotFace } from "./speaker";

interface Options {
  open: OpenSession | null;
  projects: Project[];
  space: Space;
  /** L'Assistant peut tourner sur ce Mac. */
  assistant: boolean;
  /** Un objectif de l'Assistant est en cours. */
  objectiveActive: boolean;
  /** Qui peut mener une nouvelle session, à part le bot du modèle local. */
  leads: LeadChoice[];
  showTerminal: boolean;
  showCanvas: boolean;
  version: string;
  run: {
    newSession: (projectId: string, isolated?: boolean, lead?: Lead) => void;
    newChat: () => void;
    newObjective: () => void;
    stopAll: () => void;
    addProject: () => void;
    toggleTerminal: () => void;
    toggleCanvas: () => void;
    openDialog: (name: "changes" | "docs") => void;
    rename: (sessionId: string) => void;
    compact: () => void;
    openSettings: () => void;
    checkForUpdates: () => void;
  };
}

export function paletteActions({ open, projects, space, assistant, objectiveActive, leads, showTerminal, showCanvas, version, run }: Options): PaletteAction[] {
  const actions: PaletteAction[] = [];
  const here = (open && !open.chat ? open.project : undefined) ?? projects[0];
  if (assistant) {
    actions.push(
      { id: "chat", label: "Nouvelle conversation avec l'Assistant", icon: <ChatIcon />, hint: space === "assistant" ? `${MOD}N` : undefined, run: run.newChat },
      { id: "objective", label: "Nouvel objectif de l'Assistant", icon: <Clock />, run: run.newObjective },
    );
  }
  if (objectiveActive) actions.push({ id: "stop-all", label: "Arrêt d'urgence de l'Assistant", icon: <Stop />, run: run.stopAll });
  if (here) {
    actions.push({ id: "new", label: `Nouvelle session dans ${here.name}`, icon: <Plus />, hint: space === "code" ? `${MOD}N` : undefined, run: () => run.newSession(here.id) });
    if (here.is_git) actions.push({ id: "new-iso", label: `Nouvelle session isolée dans ${here.name}`, icon: <Branch />, run: () => run.newSession(here.id, true) });
    for (const l of leads)
      actions.push({
        id: `new-with-${l.name}`,
        label: `Nouvelle session avec ${l.name} dans ${here.name}`,
        icon: l.face ? <BotFace face={l.face} tinted /> : <TermIcon />,
        run: () => run.newSession(here.id, here.is_git, l.lead),
      });
  }
  for (const p of projects)
    if (p.id !== here?.id) actions.push({ id: `new-${p.id}`, label: `Nouvelle session dans ${p.name}`, icon: <Plus />, run: () => run.newSession(p.id) });
  actions.push({ id: "add", label: "Ajouter un dossier", icon: <Folder />, run: run.addProject });
  if (open && !open.chat) {
    actions.push(
      { id: "term", label: showTerminal ? "Masquer le terminal" : "Afficher le terminal", icon: <TermIcon />, hint: "Ctrl+`", run: run.toggleTerminal },
      { id: "canvas", label: showCanvas ? "Masquer le canevas de design" : "Afficher le canevas de design", icon: <Frames />, run: run.toggleCanvas },
      { id: "changes", label: "Voir les modifications", icon: <Diff />, run: () => run.openDialog("changes") },
      { id: "rename", label: "Renommer la session", icon: <Pencil />, run: () => run.rename(open.session.id) },
      { id: "docs", label: "Index des documents", icon: <Book />, run: () => run.openDialog("docs") },
    );
    if (!open.view.running && !open.agent) actions.push({ id: "compact", label: "Résumer le contexte maintenant", icon: <ListCheck />, run: run.compact });
  }
  actions.push(
    { id: "settings", label: "Réglages", icon: <Gear />, hint: `${MOD},`, run: run.openSettings },
    { id: "update", label: "Rechercher des mises à jour", icon: <Refresh />, hint: version ? `v${version}` : undefined, run: run.checkForUpdates },
  );
  return actions;
}
