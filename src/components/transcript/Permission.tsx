import { api } from "../../api";
import type { ToolBlock } from "../../blocks";
import { Dots } from "../Dots";
import { Kbd, MOD } from "../Kbd";
import { toolLabel } from "./tools";
import { useSpeaker } from "../../speaker";

/** Affiche un diff simple : lignes « - » en rouge, « + » en vert. */
export function DiffView({ text }: { text: string }) {
  return (
    <pre className="selectable font-mono text-xs leading-5 overflow-x-auto">
      {text.split("\n").map((l, i) => (
        <div
          key={i}
          className={
            l.startsWith("+ ")
              ? "bg-ok/10 text-ok"
              : l.startsWith("- ")
                ? "bg-bad/10 text-bad"
                : "text-muted"
          }
        >
          {l || " "}
        </div>
      ))}
    </pre>
  );
}

/** Touche posée dans un bouton, à 4 px de son bord : droite, pour un bouton arrondi à 4 au plus. */
const KEY = "h-6 rounded-none";

/** Une demande d'autorisation, détachée du fil. Arrondi 12 : blocs et boutons à 4, à 8 px du bord. */
export function PermissionCard({ tool }: { tool: ToolBlock }) {
  const p = tool.permission!;
  const speaker = useSpeaker();
  const isDiff = tool.name === "edit_file";
  return (
    <div id={`perm-${p.requestId}`} className="flex flex-col gap-3 p-2 rounded-xl frame frame-accent-line bg-accent-soft">
      <div className="flex items-center gap-3 px-2 pt-1 text-sm font-medium">
        <span className="flex-1 min-w-0 wrap-anywhere">
          {speaker.name} demande l'autorisation : <span className="font-mono">{p.title}</span>
        </span>
        <Dots size="small" tone="waiting" />
      </div>
      {p.detail && (
        <div className="max-h-64 overflow-auto rounded-md bg-bg frame px-3 py-2">
          {isDiff ? (
            <DiffView text={p.detail.trimEnd()} />
          ) : (
            <pre className="selectable font-mono text-xs whitespace-pre-wrap">{p.detail}</pre>
          )}
        </div>
      )}
      <PermissionButtons requestId={p.requestId} toolName={tool.name} />
    </div>
  );
}

/** Autoriser / Toujours / Refuser, avec leurs raccourcis (gérés par l'application). `rounded` : leur arrondi, selon leur carte. */
export function PermissionButtons({ requestId, toolName, rounded = "rounded-md" }: { requestId: string; toolName: string; rounded?: string }) {
    return (
    <div className="flex flex-wrap items-center gap-2">
      <button className={`btn btn-primary h-8 px-4 ${rounded}`} onClick={() => api.respondPermission(requestId, "allow")}>
        Autoriser <kbd className="font-mono opacity-60">↵</kbd>
      </button>
      <button
        className={`btn h-8 pr-1 text-fg ${rounded}`}
        title={`Ne plus demander pour « ${toolLabel(toolName)} » dans cette session`}
        onClick={() => api.respondPermission(requestId, "always")}
      >
        Toujours dans cette session <Kbd className={KEY}>{MOD}↵</Kbd>
      </button>
      <button className={`btn btn-ghost h-8 pr-1 ml-auto hover:text-bad ${rounded}`} onClick={() => api.respondPermission(requestId, "deny")}>
        Refuser <Kbd className={KEY}>Échap</Kbd>
      </button>
    </div>
  );
}
