// Ce qui résume un tour fini : le « En bref » écrit par l'agent en tête de sa réponse, puis sous
// elle les fichiers modifiés.
import { useContext } from "react";
import type { ToolBlock } from "../../blocks";
import { Actions } from "./actions";
import { CopyButton, Markdown } from "./Markdown";
import { changedFiles } from "./steps";

/** La conclusion de la réponse en phrase d'accroche, marquée « En bref », avec de quoi la copier. */
export function BriefLead({ title, detail }: { title: string; detail: string }) {
  return (
    <div className="group flex items-start gap-2">
      <div className="md flex-1 min-w-0 text-base leading-6 [&_p]:inline [&>div]:inline">
        <span className="inline-flex items-center h-5 px-2 mr-2 rounded-sm bg-accent-soft text-accent-ink font-mono text-xs align-text-bottom">
          EN BREF
        </span>
        <span className="font-medium">
          <Markdown text={title} />
        </span>
        {detail && (
          <>
            {" "}
            <Markdown text={detail} />
          </>
        )}
      </div>
      <CopyButton get={() => (detail ? `${title}\n${detail}` : title)} className="shrink-0 rounded-sm opacity-0 group-hover:opacity-100 focus-visible:opacity-100" />
    </div>
  );
}

/**
 * Les fichiers écrits pendant le tour, avec une barre des lignes ajoutées et retirées ; un clic
 * ouvre le diff. Carte arrondie à 12, lignes arrondies à 4, à 8 px du bord.
 */
export function ChangesCard({ tools }: { tools: ToolBlock[] }) {
  const { onOpenFile } = useContext(Actions);
  const rows = changedFiles(tools);
  if (rows.length === 0) return null;
  const max = Math.max(...rows.map((r) => r.added + r.removed), 1);
  const added = rows.reduce((n, r) => n + r.added, 0);
  const removed = rows.reduce((n, r) => n + r.removed, 0);
  return (
    <section aria-label="Fichiers modifiés pendant ce tour" className="@container rounded-xl frame p-2">
      <div className="flex items-center gap-2 h-8 px-2">
        <h3 className="label flex-1 truncate">
          Modifications · {rows.length} fichier{rows.length > 1 ? "s" : ""}
        </h3>
        <span className="font-mono text-xs" title="D'après les écritures de ce tour">
          <span className="text-ok">+{added}</span> {removed > 0 && <span className="text-bad">−{removed}</span>}
        </span>
      </div>
      {rows.map((r) => (
        <button
          key={r.path}
          disabled={!onOpenFile}
          onClick={() => onOpenFile?.(r.path)}
          title={`${r.path} : voir le diff`}
          className="w-full flex items-center gap-3 h-10 px-2 rounded-md text-left hover:bg-hover disabled:hover:bg-transparent"
        >
          <span className="flex-1 min-w-0 font-mono text-xs truncate">{r.path}</span>
          <span className="hidden @sm:flex gap-1 w-24 shrink-0" aria-hidden="true">
            {r.added > 0 && <span className="h-1 rounded-full bg-ok" style={{ width: `${(r.added / max) * 100}%` }} />}
            {r.removed > 0 && <span className="h-1 rounded-full bg-bad" style={{ width: `${(r.removed / max) * 100}%` }} />}
          </span>
          <span className="w-20 shrink-0 text-right font-mono text-xs">
            <span className="text-ok">+{r.added}</span> {r.removed > 0 && <span className="text-bad">−{r.removed}</span>}
          </span>
        </button>
      ))}
    </section>
  );
}
