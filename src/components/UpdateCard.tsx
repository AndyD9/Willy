import type { UpdateState } from "../updates";
import { Cross, Spinner } from "./icons";

/** Mise à jour disponible, en cours d'installation ou en échec, en bas de la barre latérale. */
export function UpdateCard({ state: up, onDismiss, onInstall }: { state: UpdateState; onDismiss: () => void; onInstall: () => void }) {
  if (!(up.kind === "available" || up.kind === "installing" || (up.kind === "error" && up.update))) return null;
  return (
    <div className="rounded-lg border border-accent/40 bg-accent/10 p-3 space-y-2 text-xs">
      {up.kind === "installing" ? (
        <>
          <div className="flex items-center gap-2">
            <Spinner className="text-link" />
            <span className="truncate">
              {up.total && up.done >= up.total ? "Installation…" : `Téléchargement de Willy ${up.update.version}…`}
            </span>
          </div>
          {up.total ? (
            <div className="h-1 rounded bg-hover overflow-hidden">
              <div className="h-full bg-accent" style={{ width: `${Math.min(100, Math.round((up.done / up.total) * 100))}%` }} />
            </div>
          ) : null}
        </>
      ) : (
        <>
          <div className="flex items-center gap-2">
            <span className="flex-1 min-w-0">
              {up.kind === "error" ? (
                <span className="text-bad">La mise à jour a échoué.</span>
              ) : (
                <>
                  <span className="font-medium">Willy {up.update!.version}</span>{" "}
                  <span className="text-muted">est disponible</span>
                </>
              )}
            </span>
            <button className="btn-icon btn-icon-sm" title="Plus tard" aria-label="Plus tard" onClick={onDismiss}>
              <Cross />
            </button>
          </div>
          {up.kind === "error" && <div className="text-faint truncate" title={up.message}>{up.message}</div>}
          <button className="btn btn-sm btn-primary w-full" onClick={onInstall}>
            {up.kind === "error" ? "Réessayer" : "Installer et redémarrer"}
          </button>
        </>
      )}
    </div>
  );
}
