import { api } from "../../api";
import type { ToolBlock } from "../../blocks";
import { Kbd, MOD } from "../Kbd";
import { TOOL_LABELS } from "./tools";
import { useSpeaker } from "../../speaker";
import { PROMPT, type Level } from "./levels";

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

/** `level` : arrondis des blocs et boutons, donnés par la carte de l'outil (arrondis imbriqués). */
export function PermissionPrompt({ tool, level }: { tool: ToolBlock; level: Level }) {
  const p = tool.permission!;
  const speaker = useSpeaker();
  const isDiff = tool.name === "edit_file";
  return (
    <div id={`perm-${p.requestId}`} className="flex flex-col gap-3">
      <div className="px-2 pt-1 text-sm font-medium">
        {speaker.name} demande l'autorisation : <span className="font-mono">{p.title}</span>
      </div>
      {p.detail && (
        <div className={`max-h-64 overflow-auto ${level.inner} bg-bg border border-line px-3 py-2`}>
          {isDiff ? (
            <DiffView text={p.detail.trimEnd()} />
          ) : (
            <pre className="selectable font-mono text-xs whitespace-pre-wrap">{p.detail}</pre>
          )}
        </div>
      )}
      <PermissionButtons requestId={p.requestId} toolName={tool.name} level={level} />
    </div>
  );
}

/** Autoriser / Toujours / Refuser, avec leurs raccourcis (gérés par l'application). */
export function PermissionButtons({ requestId, toolName, level = PROMPT }: { requestId: string; toolName: string; level?: Level }) {
  const label = TOOL_LABELS[toolName] ?? toolName;
  const { inner: rounded, key } = level;
  return (
    <div className="flex flex-wrap items-center gap-2">
      <button className={`btn btn-primary h-8 px-4 ${rounded}`} onClick={() => api.respondPermission(requestId, "allow")}>
        Autoriser <kbd className="font-mono opacity-60">↵</kbd>
      </button>
      <button
        className={`btn h-8 pr-1 text-fg ${rounded}`}
        title={`Ne plus demander pour « ${label} » dans cette session`}
        onClick={() => api.respondPermission(requestId, "always")}
      >
        Toujours dans cette session <Kbd className={key}>{MOD}↵</Kbd>
      </button>
      <button className={`btn btn-ghost h-8 pr-1 ml-auto hover:text-bad ${rounded}`} onClick={() => api.respondPermission(requestId, "deny")}>
        Refuser <Kbd className={key}>Échap</Kbd>
      </button>
    </div>
  );
}
