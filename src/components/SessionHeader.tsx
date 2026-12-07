import type { Changes, Project, Session } from "../api";
import { Book, Branch, Diff, Terminal as TermIcon } from "./icons";

/** Barre du haut de la session : titre, branche ou dossier, modifications, documents, terminal. */
export function SessionHeader(p: {
  session: Session;
  project: Project;
  changes: Changes | null;
  showTerminal: boolean;
  onOpenChanges: () => void;
  onOpenDocs: () => void;
  onToggleTerminal: () => void;
}) {
  const { session, project, changes } = p;
  return (
    <>
      <span data-tauri-drag-region className="text-sm font-medium truncate">
        {session.title}
      </span>
      {session.branch ? (
        <span className="flex items-center gap-1 text-xs font-mono text-link shrink-0" title={`Session isolée : ${session.worktree}`}>
          <Branch />
          {session.branch}
        </span>
      ) : (
        <span data-tauri-drag-region className="text-xs text-faint font-mono truncate">
          {project.path}
        </span>
      )}
      <div className="ml-auto flex items-center gap-2 shrink-0">
        {changes && (
          <button onClick={p.onOpenChanges} className="btn" title="Voir les modifications">
            <Diff />
            {changes.files.length > 0 ? (
              <>
                {changes.files.length} fichier{changes.files.length > 1 ? "s" : ""}
                <span className="font-mono text-ok">+{changes.files.reduce((n, f) => n + f.added, 0)}</span>
                <span className="font-mono text-bad">−{changes.files.reduce((n, f) => n + f.removed, 0)}</span>
              </>
            ) : (
              "Aucune modification"
            )}
          </button>
        )}
        <button onClick={p.onOpenDocs} className="btn" title="Index des documents">
          <Book /> Documents
        </button>
        <button
          onClick={p.onToggleTerminal}
          className={`btn ${p.showTerminal ? "btn-on" : ""}`}
          aria-pressed={p.showTerminal}
          title="Terminal (Ctrl+`)"
        >
          <TermIcon /> Terminal
        </button>
      </div>
    </>
  );
}
