import { api } from "../../api";
import type { ToolBlock } from "../../blocks";
import { Kbd, MOD } from "../Kbd";
import { TOOL_LABELS } from "./tools";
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

export function PermissionPrompt({ tool }: { tool: ToolBlock }) {
  const p = tool.permission!;
  const speaker = useSpeaker();
  const isDiff = tool.name === "edit_file";
  return (
    <div id={`perm-${p.requestId}`} className="mt-2 border border-line-strong border-l-4 border-l-fg bg-panel p-4">
      <div className="text-sm font-medium mb-3">
        {speaker.name} demande l'autorisation : <span className="font-mono">{p.title}</span>
      </div>
      {p.detail && (
        <div className="max-h-64 overflow-auto bg-bg border border-line px-3 py-2 mb-4">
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

/** Autoriser / Toujours / Refuser, avec leurs raccourcis (gérés par l'application). */
export function PermissionButtons({ requestId, toolName }: { requestId: string; toolName: string }) {
  const label = TOOL_LABELS[toolName] ?? toolName;
  return (
    <div className="flex flex-wrap items-center gap-2">
      <button className="btn btn-primary h-8 px-4" onClick={() => api.respondPermission(requestId, "allow")}>
        Autoriser <kbd className="font-mono opacity-60">↵</kbd>
      </button>
      <button
        className="btn h-8 text-fg"
        title={`Ne plus demander pour « ${label} » dans cette session`}
        onClick={() => api.respondPermission(requestId, "always")}
      >
        Toujours dans cette session <Kbd>{MOD}↵</Kbd>
      </button>
      <button className="btn btn-ghost h-8 ml-auto hover:text-bad" onClick={() => api.respondPermission(requestId, "deny")}>
        Refuser <Kbd>Échap</Kbd>
      </button>
    </div>
  );
}
