import { versionLabel } from "../appId";
import { CHANGELOG } from "../changelog";
import { Dialog } from "./Dialog";

/** Nouveautés des dernières versions, la version installée en premier repère. */
export function ChangelogDialog({ version, onClose }: { version: string; onClose: () => void }) {
  return (
    <Dialog title="Nouveautés" size="w-128 max-h-[80vh]" onClose={onClose}>
      <div className="p-4 space-y-4 overflow-y-auto">
        {CHANGELOG.map((v) => (
          <section key={v.version} className="space-y-2">
            <h2 className="flex items-center gap-2 text-xs font-mono">
              <span className={v.version === version ? "text-fg" : "text-muted"}>{versionLabel(v.version)}</span>
              {v.version === version && <span className="text-xs font-sans text-link">installée</span>}
            </h2>
            <ul className="space-y-1 text-sm text-muted list-disc pl-4">
              {v.changes.map((c) => (
                <li key={c}>{c}</li>
              ))}
            </ul>
          </section>
        ))}
      </div>
    </Dialog>
  );
}
