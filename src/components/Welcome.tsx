import type { ReactNode } from "react";
import type { Project, Session } from "../api";
import { ago } from "../appHelpers";
import { APP_NAME } from "../appId";
import { Folder, Plus } from "./icons";
import { Kbd, MOD } from "./Kbd";

/** Aucune session ouverte. */
export function Welcome(p: { projects: Project[]; model: string | undefined; onAddProject: () => void; onNewSession: (projectId: string) => void }) {
  return (
    <div className="flex-1 flex items-center justify-center">
      <div className="text-center max-w-sm">
        <div className="mx-auto mb-4 size-12 bg-fg text-bg flex items-center justify-center font-mono text-xl font-medium">
          W
        </div>
        <div className="label mb-2">{APP_NAME}</div>
        <h1 className="text-xl font-medium tracking-tight mb-2">Un agent dans tes dossiers</h1>
        <p className="text-sm text-muted mb-6">
          Il travaille avec tes modèles locaux.
          {p.model && (
            <>
              {" "}
              Modèle actuel : <span className="font-mono text-fg">{p.model}</span>.
            </>
          )}
        </p>
        {p.projects.length === 0 ? (
          <button onClick={p.onAddProject} className="btn btn-primary h-8 px-4 text-sm">
            <Folder />
            Ajouter un dossier
          </button>
        ) : (
          <button onClick={() => p.onNewSession(p.projects[0].id)} className="btn btn-primary h-8 px-4 text-sm">
            <Plus />
            Nouvelle session dans {p.projects[0].name}
          </button>
        )}
      </div>
    </div>
  );
}

/** Session ouverte mais encore vide : le titre, au-dessus de la zone de saisie. */
export function EmptySession({ projectName, branch }: { projectName: string; branch: string | null }) {
  return (
    <div className="pt-[12vh] pb-4 text-center">
      <div className="label mb-3">
        Session · {projectName}
        {branch && ` · ${branch}`}
      </div>
      <h1 className="text-2xl font-medium tracking-tight mb-2">
        Que fait-on dans <span className="font-mono tracking-tighter">{projectName}</span> ?
      </h1>
      <div className="text-sm text-muted">
        Tape <span className="font-mono text-fg">@</span> pour joindre un fichier ou un dossier, ou glisse-les depuis le
        Finder.
      </div>
    </div>
  );
}

/** Raccourci proposé sous la zone de saisie d'une session vide. */
export interface StartAction {
  label: string;
  icon: ReactNode;
  /** Libellé en mono (une commande). */
  mono?: boolean;
  run: () => void;
}

/** Rangée de cases accolées, de largeurs égales. */
const CELLS = "grid grid-flow-col auto-cols-fr border border-line divide-x divide-line";

/** Sous la zone de saisie d'une session vide : raccourcis, touches, et les dernières sessions du dossier. */
export function SessionStart(p: {
  actions: StartAction[];
  /** Sessions récentes du même dossier, la plus récente d'abord. */
  recent: Session[];
  /** Qui mène cette session (« modèle local », « Claude Code »…). */
  engineOf: (s: Session) => string;
  onSelectSession: (s: Session) => void;
}) {
  return (
    <>
      {p.actions.length > 0 && (
        <div className={CELLS}>
          {p.actions.map((a) => (
            <button
              key={a.label}
              className="h-10 min-w-0 flex items-center justify-center gap-2 px-3 text-xs text-muted hover:bg-hover hover:text-fg"
              onClick={a.run}
            >
              {a.icon}
              <span className={`truncate ${a.mono ? "font-mono" : ""}`}>{a.label}</span>
            </button>
          ))}
        </div>
      )}
      <div className="mt-6 flex items-center justify-center gap-6 text-xs text-faint">
        <span className="flex items-center gap-2">
          <Kbd>{MOD}K</Kbd> chercher
        </span>
        <span className="flex items-center gap-2">
          <Kbd>{MOD}N</Kbd> nouvelle session
        </span>
        <span className="flex items-center gap-2">
          <Kbd>Échap</Kbd> interrompre
        </span>
      </div>
      {p.recent.length > 0 && (
        <div className="mt-auto pt-8">
          <div className="label h-8 flex items-center">Sessions récentes</div>
          <div className={CELLS}>
            {p.recent.map((s) => (
              <button
                key={s.id}
                className="h-20 min-w-0 flex flex-col p-3 text-left text-xs hover:bg-hover"
                title={s.title}
                onClick={() => p.onSelectSession(s)}
              >
                <span className="line-clamp-2">{s.title}</span>
                <span className="mt-auto flex justify-between gap-2 font-mono text-faint">
                  <span className="truncate">{p.engineOf(s)}</span>
                  <span className="shrink-0">{ago(s.updated_at)}</span>
                </span>
              </button>
            ))}
          </div>
        </div>
      )}
    </>
  );
}
