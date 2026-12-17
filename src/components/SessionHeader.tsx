import { useEffect, useState, type ReactNode } from "react";
import type { Changes, Project, Session } from "../api";
import { changeTotals, since } from "../appHelpers";
import { BotFace, type Speaker } from "../speaker";
import { Book, Branch, Columns, Diff, Frames, More, PanelLeft, Pencil } from "./icons";

/** Étiquette en mono de l'en-tête (dossier, branche, bot) ; sans place, elle la laisse au titre. */
export function Tag({ children, title }: { children: ReactNode; title?: string }) {
  return (
    <span title={title} className="hidden @md:inline-flex items-center gap-2 h-6 px-2 rounded-sm border border-line font-mono text-xs uppercase text-muted min-w-0 max-w-64">
      {children}
    </span>
  );
}

/**
 * Barre du haut du panneau : le bouton de la liste, le titre, puis ce qui suit. Boutons de 40 px
 * à 8 px des bords : arrondi 8, pour le panneau arrondi à 16. Sert aussi à déplacer la fenêtre.
 */
export function PaneHeader({ lead, title, children }: { lead?: ReactNode; title: string; children?: ReactNode }) {
  return (
    <header data-tauri-drag-region className="shrink-0 flex items-center gap-3 min-h-14 p-2 rule-b">
      {lead}
      <h1 data-tauri-drag-region className={`flex-1 min-w-0 text-base font-semibold truncate ${lead ? "" : "pl-4"}`}>
        {title}
      </h1>
      {children}
    </header>
  );
}

/**
 * En-tête de la session ouverte : son titre, son dossier, sa branche et qui la mène, ses
 * modifications, et ses autres actions dans un menu.
 */
export function SessionHeader(p: {
  /** Avant le titre : le bouton qui montre ou cache la liste. */
  lead?: ReactNode;
  /** Avant le menu : le bouton du terminal. */
  actions?: ReactNode;
  session: Session;
  project: Project;
  /** Couleur du dossier (bg-*), la même que dans la barre latérale. */
  dot: string;
  changes: Changes | null;
  /** Qui mène la session, et son IA (un modèle ou un agent CLI). */
  speaker: Speaker;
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
}) {
  const { session, project, changes } = p;
  const total = changeTotals(changes);
  const [menu, setMenu] = useState(false);

  useEffect(() => {
    if (!menu) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      setMenu(false);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [menu]);

  const item = (icon: ReactNode, label: string, run: () => void, on?: boolean) => (
    <button
      role={on === undefined ? "menuitem" : "menuitemcheckbox"}
      aria-checked={on}
      className="menu-item"
      onClick={() => {
        setMenu(false);
        run();
      }}
    >
      {icon}
      <span className="flex-1">{label}</span>
      {on && <span className="mark bg-accent" />}
    </button>
  );

  return (
    <header data-tauri-drag-region className="shrink-0 flex items-center gap-3 min-h-14 p-2 rule-b">
      {p.lead}
      <div data-tauri-drag-region className="@container flex-1 min-w-0 flex items-center gap-3">
        <h1 className="min-w-0 text-base font-semibold truncate" title={`${p.speaker.name} · ${p.ai} · ${since(session.updated_at)}`}>
          {session.title}
        </h1>
        <Tag title={project.path}>
          <span className={`mark ${p.dot}`} />
          <span className="truncate">{project.name}</span>
        </Tag>
        {session.branch && (
          <Tag title={`Session isolée : ${session.worktree}`}>
            <Branch className="shrink-0" />
            <span className="truncate normal-case">{session.branch}</span>
          </Tag>
        )}
        {p.speaker.face && (
          <Tag title={`${p.speaker.name} mène la session, avec ${p.ai}`}>
            <BotFace face={p.speaker.face} tinted />
            <span className="truncate normal-case">{p.speaker.name}</span>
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
      <div className="relative">
        <button
          className="btn-icon size-10 rounded-md"
          aria-label="Plus d'actions"
          title="Plus d'actions"
          aria-haspopup="menu"
          aria-expanded={menu}
          onClick={() => setMenu(!menu)}
        >
          <More />
        </button>
        {menu && (
          <>
            <div className="fixed inset-0 z-30" onClick={() => setMenu(false)} />
            <div role="menu" className="absolute right-0 top-12 z-40 w-64 menu p-1">
              {item(<Diff />, "Voir les modifications", p.onOpenChanges)}
              {item(<Book />, "Index des documents", p.onOpenDocs)}
              {item(<Frames />, "Canevas de design", p.onToggleCanvas, p.showCanvas)}
              {item(<PanelLeft className="-scale-x-100" />, "Panneau de la session", p.onTogglePanel, p.showPanel)}
              <div className="sep" />
              {item(<Pencil />, "Renommer la session", p.onRename)}
            </div>
          </>
        )}
      </div>
    </header>
  );
}
