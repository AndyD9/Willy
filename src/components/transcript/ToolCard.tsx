import { useContext, useState } from "react";
import type { ToolBlock } from "../../blocks";
import { Chevron, Search } from "../icons";
import { BlockList, type Item } from "../Transcript";
import { Actions } from "./actions";
import { Markdown } from "./Markdown";
import { DiffView, PermissionPrompt } from "./Permission";
import { PATH_TOOLS, TOOL_LABELS, editDiff, parseArgs, str, toolIcon, toolSummary } from "./tools";

/** Statut d'un outil ou d'un groupe : pastille verte, rouge, ou qui pulse. */
function StatusDot({ status }: { status: ToolBlock["status"] }) {
  if (status === "running")
    return <span title="En cours" className="size-2 rounded-full bg-ok ring-4 ring-ok/20 dot-pulse" />;
  if (status === "done") return <span title="Terminé" aria-label="Terminé" className="size-2 rounded-full bg-ok" />;
  return <span title="Échec" aria-label="Échec" className="size-2 rounded-full bg-bad" />;
}

export function ToolCard({ tool }: { tool: ToolBlock }) {
  const isTask = tool.name === "task";
  const [open, setOpen] = useState(false);
  const { onOpenFile } = useContext(Actions);
  const a = parseArgs(tool.args);
  const pending = tool.permission?.resolved === null;
  const expanded = open || pending || (isTask && tool.status === "running");
  const summary = toolSummary(tool.name, a);
  const path = PATH_TOOLS.has(tool.name) ? str(a.path) || "." : "";

  return (
    <div className="rounded-lg border border-line bg-panel">
      <div
        role="button"
        tabIndex={0}
        className="w-full flex items-center gap-2 px-3 h-8 text-left hover:bg-hover/50 rounded-lg cursor-default"
        aria-expanded={expanded}
        onClick={() => setOpen(!expanded)}
        onKeyDown={(e) => {
          if (e.target === e.currentTarget && (e.key === "Enter" || e.key === " ")) {
            e.preventDefault();
            setOpen(!expanded);
          }
        }}
      >
        <span className="text-muted">{toolIcon(tool.name)}</span>
        <span className="text-xs font-medium shrink-0">{TOOL_LABELS[tool.name] ?? tool.name}</span>
        {path && onOpenFile ? (
          <button
            className="text-xs text-muted font-mono truncate min-w-0 hover:text-link hover:underline"
            title={tool.name === "list_dir" ? "Afficher dans le Finder" : "Voir le diff s'il a changé, sinon afficher dans le Finder"}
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
          {pending ? (
            <span className="flex items-center gap-2 text-xs text-link">
              <span className="size-2 rounded-full bg-accent dot-pulse" />
              en attente
            </span>
          ) : (
            <StatusDot status={tool.status} />
          )}
          <Chevron open={expanded} className="text-faint" />
        </span>
      </div>

      {expanded && (
        <div className="px-4 pb-4 space-y-3">
          {tool.name === "edit_file" && !pending && (
            <div className="rounded bg-bg border border-line px-3 py-2 max-h-72 overflow-auto">
              <DiffView text={editDiff(a)} />
            </div>
          )}
          {tool.name === "bash" && (
            <pre className="selectable font-mono text-xs rounded bg-bg border border-line px-3 py-2 whitespace-pre-wrap">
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
            <div className="border-l-2 border-accent/40 pl-4">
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
                  className={`selectable font-mono text-xs rounded bg-bg border border-line px-3 py-2 max-h-80 overflow-auto whitespace-pre-wrap ${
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

const plural = (n: number, one: string, many: string) => (n === 0 ? null : `${n} ${n > 1 ? many : one}`);

/** « Exploration : 4 fichiers lus, 2 recherches », dépliable pour voir chaque outil. */
export function ReadGroup({ items }: { items: Item[] }) {
  const [open, setOpen] = useState(false);
  const tools = items.map((i) => i.block as ToolBlock);
  const count = (...names: string[]) => tools.filter((t) => names.includes(t.name)).length;
  const parts = [
    plural(count("read_file"), "fichier lu", "fichiers lus"),
    plural(count("find_files", "grep", "search_docs"), "recherche", "recherches"),
    plural(count("list_dir"), "dossier parcouru", "dossiers parcourus"),
  ].filter(Boolean);
  const failed = tools.filter((t) => t.status === "error").length;
  const status = tools.some((t) => t.status === "running") ? "running" : "done";
  return (
    <div className="rounded-lg border border-line bg-panel">
      <button
        className="w-full flex items-center gap-2 px-3 h-8 text-left hover:bg-hover/50 rounded-lg"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <span className="text-muted">
          <Search />
        </span>
        <span className="text-xs font-medium shrink-0">Exploration</span>
        <span className="text-xs text-muted truncate min-w-0">{parts.join(", ")}</span>
        <span className="ml-auto flex items-center gap-2 shrink-0">
          {failed > 0 && (
            <span className="text-xs text-bad">
              {failed} échec{failed > 1 ? "s" : ""}
            </span>
          )}
          <StatusDot status={status} />
          <Chevron open={open} className="text-faint" />
        </span>
      </button>
      {open && (
        <div className="px-3 pb-3 space-y-2">
          {items.map(({ block, key }) => (
            <ToolCard key={key} tool={block as ToolBlock} />
          ))}
        </div>
      )}
    </div>
  );
}
