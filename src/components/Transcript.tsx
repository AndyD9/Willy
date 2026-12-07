import { useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { api } from "../api";
import type { Block, ToolBlock } from "../blocks";
import {
  Bot,
  Chevron,
  FileIcon,
  Folder,
  ListCheck,
  Pencil,
  Search,
  Spinner,
  Terminal,
} from "./icons";

function parseArgs(raw: string): Record<string, unknown> {
  try {
    const v = JSON.parse(raw);
    return v && typeof v === "object" ? v : {};
  } catch {
    return {};
  }
}

const str = (v: unknown) => (typeof v === "string" ? v : v == null ? "" : JSON.stringify(v));

const TOOL_LABELS: Record<string, string> = {
  read_file: "Lecture",
  search_docs: "Documents",
  list_dir: "Dossier",
  find_files: "Recherche de fichiers",
  grep: "Recherche",
  write_file: "Écriture",
  edit_file: "Modification",
  bash: "Commande",
  todo_write: "Plan",
  task: "Sous-agent",
};

function toolIcon(name: string) {
  switch (name) {
    case "read_file":
      return <FileIcon />;
    case "list_dir":
      return <Folder />;
    case "find_files":
    case "grep":
    case "search_docs":
      return <Search />;
    case "write_file":
    case "edit_file":
      return <Pencil />;
    case "bash":
      return <Terminal />;
    case "todo_write":
      return <ListCheck />;
    case "task":
      return <Bot />;
    default:
      return <Terminal />;
  }
}

function toolSummary(name: string, a: Record<string, unknown>): string {
  switch (name) {
    case "read_file":
    case "write_file":
    case "edit_file":
      return str(a.path);
    case "list_dir":
      return str(a.path) || ".";
    case "find_files":
      return str(a.pattern);
    case "search_docs":
      return str(a.query);
    case "grep":
      return `${str(a.pattern)}${a.path ? `  dans ${str(a.path)}` : ""}`;
    case "bash":
      return str(a.command).split("\n")[0];
    case "task":
      return str(a.description);
    case "todo_write":
      return Array.isArray(a.todos) ? `${a.todos.length} tâches` : "";
    default:
      return "";
  }
}

/** Affiche un diff simple : lignes « - » en rouge, « + » en vert. */
function DiffView({ text }: { text: string }) {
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

function editDiff(a: Record<string, unknown>) {
  const old = str(a.old_string).split("\n").map((l) => `- ${l}`);
  const neu = str(a.new_string).split("\n").map((l) => `+ ${l}`);
  return [...old, ...neu].join("\n");
}

function PermissionPrompt({ tool }: { tool: ToolBlock }) {
  const p = tool.permission!;
  const isDiff = tool.name === "edit_file";
  return (
    <div className="mt-2 rounded-lg border border-ask-line bg-ask p-4">
      <div className="text-xs font-medium mb-3">
        Willy demande l'autorisation : <span className="text-link">{p.title}</span>
      </div>
      {p.detail && (
        <div className="max-h-64 overflow-auto rounded bg-ask-code border border-ask-code-line px-3 py-2 mb-4">
          {isDiff ? (
            <DiffView text={p.detail.trimEnd()} />
          ) : (
            <pre className="selectable font-mono text-xs whitespace-pre-wrap">{p.detail}</pre>
          )}
        </div>
      )}
      <div className="flex gap-2">
        <button
          className="h-7 px-3 rounded bg-fg text-bg text-xs font-medium hover:opacity-90"
          onClick={() => api.respondPermission(p.requestId, "allow")}
        >
          Autoriser
        </button>
        <button
          className="h-7 px-3 rounded border border-faint/50 text-xs hover:bg-hover"
          onClick={() => api.respondPermission(p.requestId, "always")}
        >
          Toujours pour « {TOOL_LABELS[tool.name] ?? tool.name} » dans cette session
        </button>
        <button
          className="h-7 px-3 rounded text-xs text-muted hover:text-bad"
          onClick={() => api.respondPermission(p.requestId, "deny")}
        >
          Refuser
        </button>
      </div>
    </div>
  );
}

function ToolCard({ tool }: { tool: ToolBlock }) {
  const isTask = tool.name === "task";
  const [open, setOpen] = useState(false);
  const a = parseArgs(tool.args);
  const pending = tool.permission?.resolved === null;
  const expanded = open || pending || (isTask && tool.status === "running");

  return (
    <div className="rounded-lg border border-line bg-panel">
      <button
        className="w-full flex items-center gap-2 px-3 h-8 text-left hover:bg-hover/50 rounded-lg"
        onClick={() => setOpen(!expanded)}
      >
        <span className="text-muted">{toolIcon(tool.name)}</span>
        <span className="text-xs font-medium shrink-0">{TOOL_LABELS[tool.name] ?? tool.name}</span>
        <span className="text-xs text-muted font-mono truncate min-w-0">{toolSummary(tool.name, a)}</span>
        <span className="ml-auto flex items-center gap-2 shrink-0">
          {isTask && tool.children.length > 0 && (
            <span className="text-xs text-faint">
              {tool.children.filter((c) => c.kind === "tool").length} étapes
            </span>
          )}
          {tool.status === "running" ? (
            pending ? (
              <span className="flex items-center gap-2 text-xs text-link">
                <span className="size-2 rounded-full bg-accent dot-pulse" />
                en attente
              </span>
            ) : (
              <span title="En cours" className="size-2 rounded-full bg-ok ring-4 ring-ok/20 dot-pulse" />
            )
          ) : tool.status === "done" ? (
            <span title="Terminé" className="size-2 rounded-full bg-ok" />
          ) : (
            <span title="Échec" className="size-2 rounded-full bg-bad" />
          )}
          <Chevron open={expanded} className="text-faint" />
        </span>
      </button>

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
                  <ReactMarkdown remarkPlugins={[remarkGfm]}>{tool.result}</ReactMarkdown>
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

function Reasoning({ text, streaming }: { text: string; streaming: boolean }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="text-xs text-faint">
      <button className="flex items-center gap-1 hover:text-muted" onClick={() => setOpen(!open)}>
        <Chevron open={open} />
        {streaming ? "Réflexion…" : "Réflexion"}
      </button>
      {open && <div className="mt-1 pl-5 whitespace-pre-wrap selectable italic">{text}</div>}
    </div>
  );
}

function SummaryDivider({ text, covered, pending }: { text: string; covered: number; pending: boolean }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="py-1">
      <div className="flex items-center gap-3 text-xs text-faint">
        <div className="flex-1 border-t border-dashed border-line" />
        {pending ? (
          <span className="flex items-center gap-2">
            <Spinner className="w-4 h-4" /> Résumé du contexte en cours…
          </span>
        ) : (
          <button className="flex items-center gap-1 hover:text-muted" onClick={() => setOpen(!open)}>
            <Chevron open={open} className="w-4 h-4" />
            Contexte résumé{covered ? ` (${covered} messages)` : ""} : le modèle ne voit plus que ce résumé et la suite
          </button>
        )}
        <div className="flex-1 border-t border-dashed border-line" />
      </div>
      {open && (
        <div className="md selectable mt-3 text-xs text-muted rounded-lg border border-line bg-panel px-3 py-2">
          <ReactMarkdown remarkPlugins={[remarkGfm]}>{text}</ReactMarkdown>
        </div>
      )}
    </div>
  );
}

function BlockView({ block }: { block: Block }) {
  switch (block.kind) {
    case "user":
      return (
        <div className="flex flex-col items-end gap-2">
          <span className="font-mono text-xs text-faint">Toi</span>
          <div className="max-w-[85%] rounded-lg border border-accent/30 bg-accent/15 px-4 py-3">
            {block.attachments.length > 0 && (
              <div className="flex flex-wrap gap-2 mb-2">
                {block.attachments.map((p) => (
                  <span
                    key={p}
                    className="inline-flex items-center gap-1 text-xs font-mono text-link bg-bg/40 rounded px-2 py-1"
                  >
                    {p.endsWith("/") ? <Folder className="w-3 h-3" /> : <FileIcon className="w-3 h-3" />}
                    {p}
                  </span>
                ))}
              </div>
            )}
            <div className="whitespace-pre-wrap selectable">{block.text}</div>
          </div>
        </div>
      );
    case "assistant":
      return (
        <div className="space-y-2">
          {block.reasoning && <Reasoning text={block.reasoning} streaming={block.streaming && !block.text} />}
          {block.text && (
            <div className="md selectable">
              <ReactMarkdown remarkPlugins={[remarkGfm]}>{block.text}</ReactMarkdown>
            </div>
          )}
        </div>
      );
    case "tool":
      return <ToolCard tool={block} />;
    case "summary":
      return <SummaryDivider text={block.text} covered={block.covered} pending={block.pending} />;
    case "error":
      return (
        <div className="rounded-lg border border-bad/40 bg-bad/5 px-3 py-2 text-xs text-bad selectable">
          {block.message}
        </div>
      );
    case "notice":
      return <div className="px-4 py-2 rounded border border-line text-xs text-muted selectable">{block.message}</div>;
  }
}

/** En-tête d'une réponse de Willy, pour la distinguer des messages de l'utilisateur. */
function AgentHeader() {
  return (
    <div className="flex items-center gap-2">
      <span className="size-6 rounded bg-fg text-bg flex items-center justify-center font-mono text-xs font-medium">W</span>
      <span className="text-xs font-medium">Willy</span>
    </div>
  );
}

type Group = { kind: "user" | "agent" | "plain"; items: { block: Block; key: string | number }[] };

/** Regroupe les blocs consécutifs de l'agent (texte, outils, erreurs) sous un seul en-tête. */
function groupBlocks(blocks: Block[]): Group[] {
  const groups: Group[] = [];
  blocks.forEach((block, i) => {
    const kind = block.kind === "user" ? "user" : block.kind === "summary" ? "plain" : "agent";
    const key = block.kind === "tool" ? block.id : i;
    const last = groups[groups.length - 1];
    if (kind === "agent" && last?.kind === "agent") last.items.push({ block, key });
    else groups.push({ kind, items: [{ block, key }] });
  });
  return groups;
}

export function BlockList({ blocks, nested }: { blocks: Block[]; nested?: boolean }) {
  if (nested)
    return (
      <div className="space-y-2 text-sm">
        {blocks.map((b, i) => (
          <BlockView key={b.kind === "tool" ? b.id : i} block={b} />
        ))}
      </div>
    );

  return (
    <div className="space-y-6">
      {groupBlocks(blocks).map((g) =>
        g.kind === "agent" ? (
          <div key={g.items[0].key} className="space-y-2">
            <AgentHeader />
            <div className="pl-8 space-y-2">
              {g.items.map(({ block, key }) => (
                <BlockView key={key} block={block} />
              ))}
            </div>
          </div>
        ) : (
          <BlockView key={g.items[0].key} block={g.items[0].block} />
        ),
      )}
    </div>
  );
}
