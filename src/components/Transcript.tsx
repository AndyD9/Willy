import { createContext, useContext, useRef, useState, type ComponentProps, type ReactNode } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { api } from "../api";
import type { Block, ToolBlock } from "../blocks";
import {
  Bot,
  Check,
  Chevron,
  Copy,
  FileIcon,
  Folder,
  ListCheck,
  Pencil,
  Refresh,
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

/** Actions sur le fil, fournies par l'application. */
export interface TranscriptActions {
  /** Modifier le dernier message (absent pendant un tour). */
  onEditLast?: () => void;
  /** Renvoyer le dernier message après une erreur (absent pendant un tour). */
  onRetry?: () => void;
  /** Ouvrir un fichier cité par un outil : son diff s'il a changé, sinon le Finder. */
  onOpenFile?: (path: string) => void;
}
const Actions = createContext<TranscriptActions>({});
export const TranscriptActionsProvider = Actions.Provider;

export const isMac = /Mac/.test(navigator.userAgent);
/** Touche de commande affichée : ⌘ sur macOS, Ctrl ailleurs. */
export const MOD = isMac ? "⌘" : "Ctrl+";

export function Kbd({ children }: { children: ReactNode }) {
  return <kbd className="kbd">{children}</kbd>;
}

async function copyText(text: string) {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    const ta = document.createElement("textarea");
    ta.value = text;
    document.body.appendChild(ta);
    ta.select();
    document.execCommand("copy");
    ta.remove();
  }
}

/** Bouton « copier » qui confirme d'une coche. */
function CopyButton({ get, className, label }: { get: () => string; className?: string; label?: string }) {
  const [done, setDone] = useState(false);
  return (
    <button
      title="Copier"
      aria-label={label ? undefined : "Copier"}
      className={`flex items-center gap-1 h-6 px-1 rounded text-xs text-faint hover:text-fg hover:bg-hover ${className ?? ""}`}
      onClick={() => {
        copyText(get());
        setDone(true);
        setTimeout(() => setDone(false), 1200);
      }}
    >
      {done ? <Check className="text-ok" /> : <Copy />}
      {label && (done ? "Copié" : label)}
    </button>
  );
}

/** Bloc de code Markdown, avec un bouton pour le copier. */
function CodeBlock({ children, node: _node, ...rest }: ComponentProps<"pre"> & { node?: unknown }) {
  const ref = useRef<HTMLPreElement>(null);
  return (
    <div className="relative group/code">
      <pre ref={ref} {...rest}>
        {children}
      </pre>
      <CopyButton
        get={() => ref.current?.innerText ?? ""}
        className="absolute top-2 right-2 bg-raised opacity-0 group-hover/code:opacity-100 focus-visible:opacity-100"
      />
    </div>
  );
}

const MD_COMPONENTS = { pre: CodeBlock };

function Markdown({ text }: { text: string }) {
  return (
    <ReactMarkdown remarkPlugins={[remarkGfm]} components={MD_COMPONENTS}>
      {text}
    </ReactMarkdown>
  );
}

export const TOOL_LABELS: Record<string, string> = {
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
    <div id={`perm-${p.requestId}`} className="mt-2 rounded-lg border border-ask-line bg-ask p-4">
      <div className="text-sm font-medium mb-3">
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
      <PermissionButtons requestId={p.requestId} toolName={tool.name} />
    </div>
  );
}

/** Autoriser / Toujours / Refuser, avec leurs raccourcis (gérés par l'application). */
export function PermissionButtons({ requestId, toolName }: { requestId: string; toolName: string }) {
  const label = TOOL_LABELS[toolName] ?? toolName;
  return (
    <div className="flex flex-wrap items-center gap-2">
      <button className="btn btn-primary" onClick={() => api.respondPermission(requestId, "allow")}>
        Autoriser <kbd className="font-mono opacity-60">↵</kbd>
      </button>
      <button
        className="btn text-fg border-faint/50"
        title={`Ne plus demander pour « ${label} » dans cette session`}
        onClick={() => api.respondPermission(requestId, "always")}
      >
        Toujours dans cette session <Kbd>{MOD}↵</Kbd>
      </button>
      <button className="btn btn-ghost hover:text-bad" onClick={() => api.respondPermission(requestId, "deny")}>
        Refuser <Kbd>Échap</Kbd>
      </button>
    </div>
  );
}

/** Outils dont l'argument `path` désigne un fichier ou un dossier qu'on peut ouvrir. */
const PATH_TOOLS = new Set(["read_file", "write_file", "edit_file", "list_dir"]);

/** Statut d'un outil ou d'un groupe : pastille verte, rouge, ou qui pulse. */
function StatusDot({ status }: { status: ToolBlock["status"] }) {
  if (status === "running")
    return <span title="En cours" className="size-2 rounded-full bg-ok ring-4 ring-ok/20 dot-pulse" />;
  if (status === "done") return <span title="Terminé" aria-label="Terminé" className="size-2 rounded-full bg-ok" />;
  return <span title="Échec" aria-label="Échec" className="size-2 rounded-full bg-bad" />;
}

function ToolCard({ tool }: { tool: ToolBlock }) {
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

function Reasoning({ text, streaming }: { text: string; streaming: boolean }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="text-xs text-faint">
      <button className="flex items-center gap-1 h-6 rounded hover:text-muted" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Chevron open={open} />
        {streaming ? "Réflexion…" : "Réflexion"}
      </button>
      {open && <div className="mt-1 ml-2 pl-3 border-l border-line whitespace-pre-wrap selectable">{text}</div>}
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
          <button className="flex items-center gap-1 h-6 rounded hover:text-muted" aria-expanded={open} onClick={() => setOpen(!open)}>
            <Chevron open={open} />
            Contexte résumé{covered ? ` (${covered} messages)` : ""} : le modèle ne voit plus que ce résumé et la suite
          </button>
        )}
        <div className="flex-1 border-t border-dashed border-line" />
      </div>
      {open && (
        <div className="md selectable mt-3 text-xs text-muted rounded-lg border border-line bg-panel px-3 py-2">
          <Markdown text={text} />
        </div>
      )}
    </div>
  );
}

function BlockView({ block, last }: { block: Block; last?: boolean }) {
  const actions = useContext(Actions);
  switch (block.kind) {
    case "user":
      return (
        <div className="group flex flex-col items-end gap-2">
          <span className="flex items-center gap-3 h-6 text-xs font-medium text-muted">
            {last && actions.onEditLast && (
              <button
                className="flex items-center gap-1 h-6 opacity-0 group-hover:opacity-100 focus-visible:opacity-100 hover:text-fg"
                title="Modifier ce message et relancer (↑ dans la zone de saisie vide)"
                onClick={actions.onEditLast}
              >
                <Pencil className="w-3 h-3" /> Modifier
              </button>
            )}
            Toi
          </span>
          <div className="max-w-[85%] rounded-lg border border-accent/30 bg-accent/15 px-4 py-3 text-sm">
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
            <div className="group/msg">
              <div className="md selectable">
                <Markdown text={block.text} />
              </div>
              {!block.streaming && (
                <CopyButton
                  get={() => block.text}
                  label="Copier"
                  className="mt-1 -ml-1 opacity-0 group-hover/msg:opacity-100 focus-visible:opacity-100"
                />
              )}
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
        <div className="flex items-start gap-3 rounded-lg border border-bad/40 bg-bad/5 px-3 py-2 text-xs text-bad">
          <span className="flex-1 min-w-0 selectable">{block.message}</span>
          {last && actions.onRetry && (
            <button className="btn btn-sm shrink-0 text-fg border-bad/40" onClick={actions.onRetry}>
              <Refresh className="w-3 h-3" /> Réessayer
            </button>
          )}
        </div>
      );
    case "notice":
      return <div className="px-3 py-2 rounded-lg border border-line bg-panel text-xs text-muted selectable">{block.message}</div>;
  }
}

/** En-tête d'une réponse de Willy, pour la distinguer des messages de l'utilisateur. */
function AgentHeader() {
  return (
    <div className="flex items-center gap-2">
      <span className="size-6 rounded bg-fg text-bg flex items-center justify-center font-mono text-xs font-medium" aria-hidden="true">
        W
      </span>
      <span className="text-xs font-medium text-muted">Willy</span>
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

/** Outils de lecture : quand ils s'enchaînent, une seule ligne les résume. */
const READ_TOOLS = new Set(["read_file", "list_dir", "find_files", "grep", "search_docs"]);

type Item = { block: Block; key: string | number };
type Row = { kind: "one"; item: Item } | { kind: "reads"; items: Item[] };

function clusterReads(items: Item[]): Row[] {
  const rows: Row[] = [];
  let buf: Item[] = [];
  const flush = () => {
    if (buf.length >= 2) rows.push({ kind: "reads", items: buf });
    else for (const item of buf) rows.push({ kind: "one", item });
    buf = [];
  };
  for (const item of items) {
    const b = item.block;
    if (b.kind === "tool" && READ_TOOLS.has(b.name) && b.permission?.resolved !== null) buf.push(item);
    else {
      flush();
      rows.push({ kind: "one", item });
    }
  }
  flush();
  return rows;
}

const plural = (n: number, one: string, many: string) => (n === 0 ? null : `${n} ${n > 1 ? many : one}`);

/** « Exploration : 4 fichiers lus, 2 recherches », dépliable pour voir chaque outil. */
function ReadGroup({ items }: { items: Item[] }) {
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

function Rows({ items, isLast }: { items: Item[]; isLast?: (b: Block) => boolean }) {
  return (
    <>
      {clusterReads(items).map((r) =>
        r.kind === "reads" ? (
          <ReadGroup key={r.items[0].key} items={r.items} />
        ) : (
          <BlockView key={r.item.key} block={r.item.block} last={isLast?.(r.item.block)} />
        ),
      )}
    </>
  );
}

export function BlockList({ blocks, nested }: { blocks: Block[]; nested?: boolean }) {
  const lastUser = nested ? null : [...blocks].reverse().find((b) => b.kind === "user");
  const lastBlock = blocks.at(-1);
  const isLast = (b: Block) => (b.kind === "user" ? b === lastUser : b === lastBlock);
  if (nested)
    return (
      <div className="space-y-2 text-sm">
        <Rows items={blocks.map((block, i) => ({ block, key: block.kind === "tool" ? block.id : i }))} />
      </div>
    );

  return (
    <div className="space-y-6">
      {groupBlocks(blocks).map((g) =>
        g.kind === "agent" ? (
          <div key={g.items[0].key} className="space-y-2">
            <AgentHeader />
            <div className="pl-8 space-y-2">
              <Rows items={g.items} isLast={isLast} />
            </div>
          </div>
        ) : (
          <BlockView key={g.items[0].key} block={g.items[0].block} last={isLast(g.items[0].block)} />
        ),
      )}
    </div>
  );
}
