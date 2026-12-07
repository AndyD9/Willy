import type { Project } from "../api";
import { Folder, Plus } from "./icons";
import { Kbd, MOD } from "./Transcript";

/** Aucune session ouverte. */
export function Welcome(p: { projects: Project[]; model: string | undefined; onAddProject: () => void; onNewSession: (projectId: string) => void }) {
  return (
    <div className="flex-1 flex items-center justify-center">
      <div className="text-center max-w-sm">
        <div className="mx-auto mb-4 size-12 rounded-lg bg-fg text-bg flex items-center justify-center font-mono text-xl font-medium">
          W
        </div>
        <h1 className="text-xl font-medium tracking-tight mb-2">Willy</h1>
        <p className="text-sm text-muted mb-6">
          Un agent qui travaille dans tes dossiers avec tes modèles locaux.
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

/** Session ouverte mais encore vide. */
export function EmptySession({ projectName }: { projectName: string }) {
  return (
    <div className="pt-[18vh] text-center">
      <h1 className="text-lg font-medium tracking-tight mb-2">Que fait-on dans {projectName} ?</h1>
      <div className="text-sm text-muted">
        Tape <span className="font-mono text-fg">@</span> pour joindre un fichier ou un dossier, ou glisse-les depuis le
        Finder.
      </div>
      <div className="mt-6 flex items-center justify-center gap-4 text-xs text-faint">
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
    </div>
  );
}
