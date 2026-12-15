// Ce qui résume un tour fini au-dessus de sa réponse : le « En bref » écrit par l'agent, et les
// fichiers qu'il a lus pour répondre.
import { useContext } from "react";
import type { ToolBlock } from "../../blocks";
import { FileIcon, Info } from "../icons";
import { Actions } from "./actions";
import { CopyButton, Markdown } from "./Markdown";
import { filesRead } from "./steps";

/** Au-delà, la liste dit combien d'autres lectures il y a eu. */
const MAX_FILES = 8;

/** La conclusion de la réponse, mise en avant, avec de quoi la copier. */
export function BriefCard({ title, detail }: { title: string; detail: string }) {
  return (
    <div className="flex items-center gap-3 py-3 pl-4 pr-2 rounded-lg border border-accent-line bg-accent-soft text-accent-ink">
      <Info className="size-5 shrink-0" />
      <div className="md flex-1 min-w-0 flex flex-col gap-1 [&_p]:m-0">
        <div className="text-base font-semibold">
          <Markdown text={`En bref : ${title}`} />
        </div>
        {detail && (
          <div className="text-sm">
            <Markdown text={detail} />
          </div>
        )}
      </div>
      <CopyButton get={() => (detail ? `${title}\n${detail}` : title)} label="Copier" className="shrink-0 h-8 px-2 rounded-sm text-accent-ink hover:text-accent-ink hover:bg-accent/20" />
    </div>
  );
}

/** Les fichiers lus pendant le tour et les lignes rendues ; un clic ouvre le fichier. */
export function FilesRead({ tools }: { tools: ToolBlock[] }) {
  const { onOpenFile } = useContext(Actions);
  const rows = filesRead(tools);
  if (rows.length === 0) return null;
  const more = rows.length - MAX_FILES;
  return (
    <div className="rounded-lg border border-line bg-panel overflow-hidden">
      <table className="w-full text-xs">
        <thead>
          <tr className="border-b border-line">
            <th scope="col" className="label h-8 px-3 text-left font-medium">
              Fichier lu
            </th>
            <th scope="col" className="label h-8 px-3 text-right font-medium">
              Lignes
            </th>
          </tr>
        </thead>
        <tbody className="divide-y divide-line">
          {rows.slice(0, MAX_FILES).map((r) => (
            <tr key={r.id}>
              <th scope="row" className="max-w-0 w-full h-8 px-3 text-left font-normal">
                <span className="flex items-center gap-2 min-w-0">
                  <FileIcon className="shrink-0 text-faint" />
                  {onOpenFile ? (
                    <button className="font-mono truncate hover:underline" title={r.path} onClick={() => onOpenFile(r.path)}>
                      {r.path}
                    </button>
                  ) : (
                    <span className="font-mono truncate" title={r.path}>
                      {r.path}
                    </span>
                  )}
                </span>
              </th>
              <td className="h-8 px-3 text-right font-mono text-muted whitespace-nowrap">{r.lines}</td>
            </tr>
          ))}
          {more > 0 && (
            <tr>
              <td colSpan={2} className="h-8 px-3 text-faint">
                Et {more} autre{more > 1 ? "s" : ""} lecture{more > 1 ? "s" : ""}, dans les étapes.
              </td>
            </tr>
          )}
        </tbody>
      </table>
    </div>
  );
}
