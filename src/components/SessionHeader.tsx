import type { Changes, Project, Session } from "../api";
import { changeTotals } from "../appHelpers";
import { Book, Branch, Columns, Diff, Terminal as TermIcon } from "./icons";

/** Barre du haut de la session : titre, branche ou dossier, modifications, documents, terminal. */
export function SessionHeader(p: {
  session: Session;
  project: Project;
  changes: Changes | null;
  showTerminal: boolean;
  /** La session fait partie d'une comparaison de ce nombre de moteurs. */
  compared?: number;
  onCompare: () => void;
  onOpenChanges: () => void;
  onOpenDocs: () => void;
  onToggleTerminal: () => void;
}) {
  const { session, project, changes } = p;
  const total = changeTotals(changes);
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
        {!!p.compared && p.compared > 1 && (
          <button onClick={p.onCompare} className="btn" title="Comparer le travail des moteurs lancés sur cette demande, et garder le meilleur">
            <Columns /> Comparer {p.compared} moteurs
          </button>
        )}
        {changes && (
          <button onClick={p.onOpenChanges} className="btn" title="Voir les modifications">
            <Diff />
            {total.files > 0 ? (
              <>
                {total.files} fichier{total.files > 1 ? "s" : ""}
                <span className="font-mono text-ok">+{total.added}</span>
                <span className="font-mono text-bad">−{total.removed}</span>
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
