import { useEffect, useMemo, useState } from "react";
import { api } from "../api";
import { files } from "../appHelpers";
import { DiffLines, parseDiff } from "./ChangesDialog";
import { Dialog } from "./Dialog";
import { FileIcon, Spinner } from "./icons";

/** Ce que « remettre les fichiers dans leur état d'avant » changerait, fichier par fichier. */
export function RestoreDialog({ sessionId, expected, back, onClose }: { sessionId: string; expected: string; back: number; onClose: () => void }) {
  const [diff, setDiff] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api.restorePreview(sessionId, expected, back).then(setDiff, (e) => setError(String(e)));
  }, [sessionId, expected, back]);

  const parsed = useMemo(() => parseDiff(diff ?? ""), [diff]);

  return (
    <Dialog
      title={
        <span className="flex items-center gap-3">
          Ce que la restauration changerait
          {diff !== null && <span className="text-xs font-normal text-muted">{files(parsed.length)}</span>}
        </span>
      }
      size="w-full max-w-4xl h-full max-h-[85vh]"
      onClose={onClose}
    >
      <div className="flex-1 min-h-0 overflow-auto bg-bg">
        {error ? (
          <div className="p-4 text-bad text-xs selectable">{error}</div>
        ) : diff === null ? (
          <div className="p-4 flex items-center gap-2 text-xs text-muted">
            <Spinner /> Comparaison en cours…
          </div>
        ) : parsed.length === 0 ? (
          <div className="p-4 text-xs text-muted">Les fichiers sont déjà dans leur état d'avant.</div>
        ) : (
          <>
            <p className="px-3 py-2 text-xs text-muted border-b border-line">
              En rouge, ce qui disparaît ; en vert, ce qui revient. Tout ce qui a changé depuis est compté, tes propres retouches
              comprises.
            </p>
            {parsed.map((f) => (
              <section key={f.path}>
                <h3 className="sticky top-0 flex items-center gap-2 px-3 h-8 text-xs font-mono text-fg bg-panel border-b border-line">
                  <FileIcon /> {f.path}
                </h3>
                <DiffLines lines={f.lines} />
              </section>
            ))}
          </>
        )}
      </div>
    </Dialog>
  );
}
