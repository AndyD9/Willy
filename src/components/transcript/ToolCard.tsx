import { useContext, useState, type ReactNode } from "react";
import type { ToolBlock } from "../../blocks";
import { Chevron, Search } from "../icons";
import { BlockList, type Item } from "../Transcript";
import { Actions } from "./actions";
import { Markdown } from "./Markdown";
import { DiffView, PermissionPrompt } from "./Permission";
import { ReasoningText, ReasoningToggle, pressable } from "./Reasoning";
import { toolParts } from "./steps";
import { ToolImages } from "./ToolImages";
import { PATH_TOOLS, TOOL_LABELS, editDiff, parseArgs, str, toolIcon, toolSummary } from "./tools";

/** Statut d'un outil ou d'un groupe : carré vert, rouge, ou qui pulse. */
function StatusDot({ status }: { status: ToolBlock["status"] }) {
  if (status === "running")
    return <span title="En cours" className="mark bg-ok dot-pulse" />;
  if (status === "done") return <span title="Terminé" aria-label="Terminé" className="mark bg-ok" />;
  return <span title="Échec" aria-label="Échec" className="mark bg-bad" />;
}

/** `reasoning` : réflexion qui précédait l'outil, ouverte par un petit bouton de l'en-tête. */
export function ToolCard({ tool, reasoning }: { tool: ToolBlock; reasoning?: string }) {
  const isTask = tool.name === "task";
  const [open, setOpen] = useState(false);
  const [thinking, setThinking] = useState(false);
  const { onOpenFile } = useContext(Actions);
  const a = parseArgs(tool.args);
  const pending = tool.permission?.resolved === null;
  const expanded = open || pending || (isTask && tool.status === "running");
  const summary = toolSummary(tool.name, a);
  const path = PATH_TOOLS.has(tool.name) ? str(a.path) || "." : "";

  return (
    <div className="border border-line bg-panel">
      <div
        {...pressable(() => setOpen(!expanded))}
        className="w-full flex items-center gap-2 px-3 h-8 text-left hover:bg-hover/50 cursor-default"
        aria-expanded={expanded}
      >
        <span className="text-muted">{toolIcon(tool.name)}</span>
        <span className="text-xs font-medium text-fg shrink-0">{TOOL_LABELS[tool.name] ?? tool.name}</span>
        {path && onOpenFile ? (
          <button
            className="text-xs text-muted font-mono truncate min-w-0 hover:text-fg hover:underline"
            title={tool.name === "list_dir" ? "Afficher dans le Finder" : "Voir le diff s'il a changé, sinon l'ouvrir pour le modifier"}
            onClick={(e) => {
              e.stopPropagation();
              onOpenFile(path);
            }}
          >
            {summary}
          </button>
        ) : (
          <span className="text-xs text-muted font-mono truncate min-w-0">{summary}</span>
        )}
        <span className="ml-auto flex items-center gap-2 shrink-0">
          {isTask && tool.children.length > 0 && (
            <span className="text-xs text-faint">
              {tool.children.filter((c) => c.kind === "tool").length} étapes
            </span>
          )}
          {reasoning && <ReasoningToggle open={thinking} onToggle={() => setThinking(!thinking)} />}
          {pending ? (
            <span className="flex items-center gap-2 text-xs text-fg">
              <span className="mark bg-fg dot-pulse" />
              en attente
            </span>
          ) : (
            <StatusDot status={tool.status} />
          )}
          <Chevron open={expanded} className="text-faint" />
        </span>
      </div>

      {thinking && reasoning && (
        <div className="px-4 pb-3">
          <ReasoningText text={reasoning} />
        </div>
      )}
      <ToolImages names={tool.images} />

      {expanded && (
        <div className="px-4 pb-4 space-y-3">
          {tool.name === "edit_file" && !pending && (
            <div className="bg-bg border border-line px-3 py-2 max-h-72 overflow-auto">
              <DiffView text={editDiff(a)} />
            </div>
          )}
          {tool.name === "bash" && (
            <pre className="selectable font-mono text-xs bg-bg border border-line px-3 py-2 whitespace-pre-wrap">
              $ {str(a.command)}
            </pre>
          )}
          {isTask && (
            <div className="text-xs text-muted whitespace-pre-wrap selectable border-l-2 border-line pl-3">
              {str(a.prompt)}
            </div>
          )}
          {pending && <PermissionPrompt tool={tool} />}
          {isTask && tool.children.length > 0 && (
            <div className="border-l border-line-strong pl-4">
              <BlockList blocks={tool.children} nested />
            </div>
          )}
          {tool.result != null && (
            <div>
              {isTask && <div className="text-xs uppercase tracking-wide text-faint mb-1">Rapport</div>}
              {isTask && !tool.isError ? (
                <div className="md selectable text-sm">
                  <Markdown text={tool.result} />
                </div>
              ) : (
                <pre
                  className={`selectable font-mono text-xs bg-bg border border-line px-3 py-2 max-h-80 overflow-auto whitespace-pre-wrap ${
                    tool.isError ? "text-bad" : "text-muted"
                  }`}
                >
                  {tool.result}
                </pre>
              )}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

/** Une ligne qui résume plusieurs blocs, dépliable pour les voir ; `closed` : ce qui reste affiché tant qu'elle est repliée. */
export function Fold({
  icon,
  label,
  tools,
  status,
  reasoning,
  closed,
  children,
}: {
  icon: ReactNode;
  label: string;
  /** Les outils résumés : leur décompte par sorte et leurs échecs s'affichent sur la ligne. */
  tools: ToolBlock[];
  status?: ToolBlock["status"];
  /** Réflexions qui précédaient ces outils. */
  reasoning?: string;
  closed?: ReactNode;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const [thinking, setThinking] = useState(false);
  const failed = tools.filter((t) => t.status === "error").length;
  return (
    <div className="border border-line bg-panel">
      <div
        {...pressable(() => setOpen(!open))}
        className="w-full flex items-center gap-2 px-3 h-8 text-left hover:bg-hover/50 cursor-default"
        aria-expanded={open}
      >
        <span className="text-muted">{icon}</span>
        <span className="text-xs font-medium shrink-0">{label}</span>
        <span className="text-xs text-muted truncate min-w-0">{toolParts(tools).join(", ")}</span>
        <span className="ml-auto flex items-center gap-2 shrink-0">
          {failed > 0 && (
            <span className="text-xs text-bad">
              {failed} échec{failed > 1 ? "s" : ""}
            </span>
          )}
          {reasoning && <ReasoningToggle open={thinking} onToggle={() => setThinking(!thinking)} />}
          {status && <StatusDot status={status} />}
          <Chevron open={open} className="text-faint" />
        </span>
      </div>
      {thinking && reasoning && (
        <div className="px-4 pb-3">
          <ReasoningText text={reasoning} />
        </div>
      )}
      {open ? <div className="px-3 pb-3 space-y-2">{children}</div> : closed}
    </div>
  );
}

/** « Exploration : 4 fichiers lus, 2 recherches », dépliable pour voir chaque outil. */
export function ReadGroup({ items }: { items: Item[] }) {
  const tools = items.map((i) => i.block as ToolBlock);
  const reasoning = items.flatMap((i) => i.reasoning ?? []).join("\n\n");
  return (
    <Fold icon={<Search />} label="Exploration" tools={tools} reasoning={reasoning} status={tools.some((t) => t.status === "running") ? "running" : "done"}>
      {items.map(({ block, key }) => (
        <ToolCard key={key} tool={block as ToolBlock} />
      ))}
    </Fold>
  );
}
