import { useEffect, useState, type ReactNode } from "react";
import type { Changes, Project, Session } from "../api";
import { changeTotals, since } from "../appHelpers";
import { AgentIcon } from "../speaker";
import { Book, Branch, Columns, Diff, Frames, More, PanelLeft, Pencil } from "./icons";

/** Raccourcit un chemin sous le dossier personnel : /Users/x/Projets/a → ~/Projets. */
function parentDir(path: string) {
  const home = path.match(/^\/Users\/[^/]+/)?.[0];
  const rel = home ? `~${path.slice(home.length)}` : path;
  return rel.split("/").slice(0, -1).join("/") || rel;
}

/**
 * Carte d'en-tête de la session ouverte : qui la mène, son titre et sa branche, où elle travaille,
 * ses modifications, et ses autres actions dans un menu.
 */
export function SessionHeader(p: {
  session: Session;
  project: Project;
  changes: Changes | null;
  /** Qui mène la session : le modèle local ou l'agent CLI. */
  engine: string;
  showCanvas: boolean;
  showPanel: boolean;
  /** La session fait partie d'une comparaison de ce nombre de moteurs. */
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
    <div className="card shrink-0 flex items-center gap-4 p-2">
      {session.agent ? (
        <span className="tile size-12">
          <AgentIcon agent={session.agent} tinted />
        </span>
      ) : (
        <span className="brand size-12 rounded-md text-lg" aria-hidden="true">
          W
        </span>
      )}
      <div className="flex-1 min-w-0 flex flex-col gap-1">
        <div className="flex items-baseline gap-3 min-w-0">
          <span className="text-base font-semibold tracking-tight truncate">{session.title}</span>
          {session.branch && (
            <span className="hidden xl:flex items-center gap-1 font-mono text-xs text-muted min-w-0 truncate" title={`Session isolée : ${session.worktree}`}>
              <Branch />
              {session.branch}
            </span>
          )}
        </div>
        <span className="text-sm text-muted truncate" title={project.path}>
          {project.name} · {parentDir(project.path)} · {p.engine} · {since(session.updated_at)}
        </span>
      </div>
      {!!p.compared && p.compared > 1 && (
        <button onClick={p.onCompare} className="btn btn-sm" title="Comparer le travail des moteurs lancés sur cette demande, et garder le meilleur">
          <Columns /> Comparer {p.compared} moteurs
        </button>
      )}
      {changes && (
        <button
          onClick={p.onOpenChanges}
          className={`pill ${total.files > 0 ? "pill-y" : "pill-g"} hover:brightness-95`}
          title="Voir les modifications"
        >
          {total.files > 0 ? (
            <>
              {total.files} fichier{total.files > 1 ? "s" : ""}
              <span className="font-mono">+{total.added}</span>
              <span className="font-mono">−{total.removed}</span>
            </>
          ) : (
            "Aucune modification"
          )}
        </button>
      )}
      <div className="relative">
        <button
          className="btn-square size-12"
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
            <div role="menu" className="absolute right-0 top-14 z-40 w-64 menu p-1">
              {item(<Diff />, "Voir les modifications", p.onOpenChanges)}
              {item(<Book />, "Index des documents", p.onOpenDocs)}
              {item(<Frames />, "Canevas de design", p.onToggleCanvas, p.showCanvas)}
              {item(<PanelLeft className="-scale-x-100" />, "Panneau de la session", p.onTogglePanel, p.showPanel)}
              <div className="my-1 border-t border-line" />
              {item(<Pencil />, "Renommer la session", p.onRename)}
            </div>
          </>
        )}
      </div>
    </div>
  );
}
