import { useRef, useState, type ReactNode } from "react";
import { useDismiss } from "../hooks/useDismiss";
import { useMenuKeys } from "../hooks/useMenuKeys";
import type { Changes, Project, Session } from "../api";
import { changeTotals } from "../diff";
import { since } from "../time";
import { BotFace, type Speaker } from "../speaker";
import { ArrowLeft, Book, Branch, Columns, Diff, Folder, Frames, More, PanelLeft, Pencil } from "./icons";

/** Étiquette en mono de l'en-tête (dossier, branche, bot) ; sans place, elle la laisse au titre. */
export function Tag({ children, title }: { children: ReactNode; title?: string }) {
  return (
    <span title={title} className="hidden @md:inline-flex items-center gap-2 h-6 px-2 rounded-sm border border-line font-mono text-xs uppercase text-muted min-w-0 max-w-64">
      {children}
    </span>
  );
}

/**
 * Barre du haut du panneau : le titre, puis ce qui suit. Boutons de 40 px
 * à 8 px des bords : arrondi `md`, pour le panneau `xl`. Sert aussi à déplacer la fenêtre.
 */
export function PaneHeader({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <header data-tauri-drag-region className="shrink-0 flex items-center gap-3 min-h-14 p-2 pl-6 rule-b">
      <h1 data-tauri-drag-region className="flex-1 min-w-0 text-base font-semibold truncate">
        {title}
      </h1>
      {children}
    </header>
  );
}

/** Le dossier de la session, avec sa couleur (bg-*), la même que dans la barre latérale. */
export function ProjectTag({ project, dot }: { project: Project; dot: string }) {
  return (
    <Tag title={project.path}>
      <span className={`mark ${dot}`} />
      <span className="truncate">{project.name}</span>
    </Tag>
  );
}

/** Une ligne du menu ; `on` : une case, cochée ou non. */
type Item = (icon: ReactNode, label: string, run: () => void, on?: boolean) => ReactNode;

/** Les autres actions de la session, dans un menu au bout de l'en-tête. */
export function HeaderMenu({ children }: { children: (item: Item) => ReactNode }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  useDismiss(open, box, () => setOpen(false));
  useMenuKeys(open, menu);
  const item: Item = (icon, label, run, on) => (
    <button
      role={on === undefined ? "menuitem" : "menuitemcheckbox"}
      aria-checked={on}
      className="menu-item"
      onClick={() => {
        setOpen(false);
        run();
      }}
    >
      {icon}
      <span className="flex-1">{label}</span>
      {on && <span className="mark bg-accent" />}
    </button>
  );
  return (
    <div ref={box} className="relative">
      <button className="btn-icon size-10 rounded-md" aria-label="Plus d'actions" title="Plus d'actions" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
        <More />
      </button>
      {open && (
        <div ref={menu} role="menu" className="absolute right-0 top-12 z-40 w-64 menu p-1">
          {children(item)}
        </div>
      )}
    </div>
  );
}

/**
 * En-tête de la session ouverte : son titre, son dossier, sa branche et qui la mène, ses
 * modifications, et ses autres actions dans un menu.
 */
export function SessionHeader(p: {
  /** Retour au salon d'où la session a été lancée. */
  onBack?: () => void;
  /** Avant le menu : le bouton du terminal. */
  actions?: ReactNode;
  session: Session;
  project: Project;
  /** Couleur du dossier (bg-*), la même que dans la barre latérale. */
  dot: string;
  changes: Changes | null;
  /** Qui mène la session, et son IA (un modèle ou un agent CLI). */
  lead: Speaker;
  ai: string;
  showCanvas: boolean;
  showPanel: boolean;
  /** La session fait partie d'une comparaison de ce nombre de bots. */
  compared?: number;
  onCompare: () => void;
  onOpenChanges: () => void;
  onOpenDocs: () => void;
  onToggleCanvas: () => void;
  onTogglePanel: () => void;
  onRename: () => void;
  /** Session sans dossier : la ranger dans Dossiers. */
  onKeep?: () => void;
}) {
  const { session, project, changes } = p;
  const total = changeTotals(changes);

  return (
    <header data-tauri-drag-region className={`shrink-0 flex items-center gap-3 min-h-14 p-2 rule-b ${p.onBack ? "" : "pl-6"}`}>
      {p.onBack && (
        <button className="btn h-10 px-3 font-normal" title="Revenir au salon d'où cette session a été lancée" onClick={p.onBack}>
          <ArrowLeft /> Salon
        </button>
      )}
      <div data-tauri-drag-region className="@container flex-1 min-w-0 flex items-center gap-3">
        <h1 className="min-w-0 text-base font-semibold truncate" title={`${p.lead.name} · ${p.ai} · ${since(session.updated_at)}`}>
          {session.title}
        </h1>
        <ProjectTag project={project} dot={p.dot} />
        {session.branch && (
          <Tag title={`Session isolée : ${session.worktree}`}>
            <Branch className="shrink-0" />
            <span className="truncate normal-case">{session.branch}</span>
          </Tag>
        )}
        {p.lead.face && (
          <Tag title={`${p.lead.name} mène la session, avec ${p.ai}`}>
            <BotFace face={p.lead.face} tinted />
            <span className="truncate normal-case">{p.lead.name}</span>
          </Tag>
        )}
      </div>
      {!!p.compared && p.compared > 1 && (
        <button onClick={p.onCompare} className="btn btn-sm" title="Comparer le travail des bots lancés sur cette demande, et garder le meilleur">
          <Columns /> Comparer {p.compared} bots
        </button>
      )}
      {changes && total.files > 0 && (
        <button onClick={p.onOpenChanges} className="btn h-10 px-3 font-normal" title="Voir les modifications">
          {total.files} fichier{total.files > 1 ? "s" : ""}
          <span className="font-mono text-ok">+{total.added}</span>
          {total.removed > 0 && <span className="font-mono text-bad">−{total.removed}</span>}
        </button>
      )}
      {p.actions}
      <HeaderMenu>
        {(item) => (
          <>
            {item(<Diff />, "Voir les modifications", p.onOpenChanges)}
            {item(<Book />, "Index des documents", p.onOpenDocs)}
            {item(<Frames />, "Canevas de design", p.onToggleCanvas, p.showCanvas)}
            {item(<PanelLeft className="-scale-x-100" />, "Panneau de la session", p.onTogglePanel, p.showPanel)}
            <div className="sep" />
            {item(<Pencil />, "Renommer la session", p.onRename)}
            {p.onKeep && item(<Folder />, "Ranger dans Dossiers", p.onKeep)}
          </>
        )}
      </HeaderMenu>
    </header>
  );
}
