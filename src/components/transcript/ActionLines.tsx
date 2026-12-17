// Ce que fait l'agent entre deux phrases : une ligne discrète par série d'actions, le détail au clic.
// Seule une demande d'autorisation se détache en carte, parce qu'elle attend l'utilisateur.
import { useContext, useState, type ReactNode } from "react";
import { pendingPermission, type ToolBlock } from "../../blocks";
import { Dots } from "../Dots";
import { Chevron } from "../icons";
import { BlockList, type Item } from "../Transcript";
import { Actions } from "./actions";
import { Markdown } from "./Markdown";
import { DiffView, PermissionCard } from "./Permission";
import { ReasoningLine, pressable } from "./Reasoning";
import { toolsLabel, type ActionItem } from "./steps";
import { Pictures } from "./ToolImages";
import { PATH_TOOLS, editDiff, parseArgs, str, toolLabel, toolSummary } from "./tools";

/** Ce qu'une ligne dépliée montre, en retrait sous elle. */
const UNDER = "mt-2 ml-1 pl-4 rule-l";

/** Une ligne cliquable : du texte gris et un chevron, sans cadre ni icône. `busy` : c'est en cours. */
function Line({ open, onToggle, busy, children }: { open: boolean; onToggle: () => void; busy?: boolean; children: ReactNode }) {
  return (
    <button className="flex items-center gap-2 max-w-full min-h-6 text-sm text-left text-muted hover:text-fg" aria-expanded={open} onClick={onToggle}>
      <span className="truncate min-w-0">{children}</span>
      {busy && <Dots size="small" tone="working" />}
      <Chevron open={open} className="shrink-0 text-faint" />
    </button>
  );
}

const failures = (tools: ToolBlock[]) => {
  const n = tools.filter((t) => t.status === "error").length;
  return n === 0 ? "" : ` · ${n} échec${n > 1 ? "s" : ""}`;
};

/** Ce qu'un outil a reçu et rendu. */
function ToolDetail({ tool }: { tool: ToolBlock }) {
  const a = parseArgs(tool.args);
  const command = tool.name === "bash" ? str(a.command) : "";
  const diff = tool.name === "edit_file";
  if (!command && !diff && tool.result == null) return null;
  return (
    <div className="rounded-lg frame bg-panel rules overflow-hidden">
      {diff && (
        <div className="px-3 py-2 max-h-72 overflow-auto">
          <DiffView text={editDiff(a)} />
        </div>
      )}
      {command && <pre className="selectable px-3 py-2 max-h-72 overflow-auto font-mono text-xs whitespace-pre-wrap">$ {command}</pre>}
      {tool.result != null && (
        <pre className={`selectable px-3 py-2 max-h-80 overflow-auto font-mono text-xs whitespace-pre-wrap ${tool.isError ? "text-bad" : "text-muted"}`}>
          {tool.result || "(rien)"}
        </pre>
      )}
    </div>
  );
}

/** Un outil dans une série dépliée : son nom, ce qu'il vise, et son détail au clic. */
function ToolRow({ tool }: { tool: ToolBlock }) {
  const [open, setOpen] = useState(false);
  const { onOpenFile } = useContext(Actions);
  const a = parseArgs(tool.args);
  const path = PATH_TOOLS.has(tool.name) ? str(a.path) || "." : "";
  const summary = toolSummary(tool.name, a);
  return (
    <div>
      <div {...pressable(() => setOpen(!open))} className="group/tool flex items-center gap-2 min-h-6 text-xs text-muted hover:text-fg cursor-default" aria-expanded={open}>
        <span className="shrink-0">{toolLabel(tool.name)}</span>
        {path && onOpenFile ? (
          <button
            className="font-mono text-faint truncate min-w-0 hover:text-fg hover:underline"
            title={tool.name === "list_dir" ? "Afficher dans le Finder" : "Voir le diff s'il a changé, sinon l'ouvrir pour le modifier"}
            onClick={(e) => {
              e.stopPropagation();
              onOpenFile(path);
            }}
          >
            {summary}
          </button>
        ) : (
          <span className="font-mono text-faint truncate min-w-0">{summary}</span>
        )}
        {tool.status === "running" && <Dots size="small" tone="working" />}
        {tool.status === "error" && <span className="shrink-0 text-bad">échec</span>}
        <Chevron open={open} className={`shrink-0 text-faint ${open ? "" : "opacity-0 group-hover/tool:opacity-100 group-focus-visible/tool:opacity-100"}`} />
      </div>
      {open && (
        <div className="my-1">
          <ToolDetail tool={tool} />
        </div>
      )}
    </div>
  );
}

/**
 * « 5 fichiers lus, 3 commandes » : des actions qui se suivent, sur une ligne. Une action seule dit ce
 * qu'elle fait. `thinking` : réflexion que rien ne suit encore. Les images restent visibles repliées.
 */
export function ActionsLine({ items, thinking }: { items: ActionItem<Item>[]; thinking: string }) {
  const [open, setOpen] = useState(false);
  const tools = items.map((i) => i.block);
  const only = tools.length === 1 ? tools[0] : null;
  const summary = only && toolSummary(only.name, parseArgs(only.args));
  return (
    <div>
      <Line open={open} onToggle={() => setOpen(!open)}>
        {only ? toolLabel(only.name) : toolsLabel(tools)}
        {summary && <span className="ml-2 font-mono text-xs text-faint">{summary}</span>}
        {failures(tools)}
      </Line>
      {open && (
        <div className={`${UNDER} space-y-1`}>
          {items.map((i) => (
            <div key={i.key} className="space-y-1">
              {i.reasoning && <ReasoningLine text={i.reasoning} streaming={false} />}
              {only ? <ToolDetail tool={only} /> : <ToolRow tool={i.block} />}
            </div>
          ))}
          {thinking && <ReasoningLine text={thinking} streaming={false} />}
        </div>
      )}
      <Pictures names={tools.flatMap((t) => t.images)} className="mt-2" />
    </div>
  );
}

/** Les étapes d'un tour fini, phrases intermédiaires comprises, sur une ligne. */
export function StepsLine({ tools, children }: { tools: ToolBlock[]; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  return (
    <div>
      <Line open={open} onToggle={() => setOpen(!open)}>
        {toolsLabel(tools)}
        {failures(tools)}
      </Line>
      {open ? <div className={`${UNDER} space-y-3`}>{children}</div> : <Pictures names={tools.flatMap((t) => t.images)} className="mt-2" />}
    </div>
  );
}

/** Un sous-agent : sa tâche sur une ligne ; au clic, sa consigne, ce qu'il a fait et son rapport. */
export function SubAgent({ tool, reasoning }: { tool: ToolBlock; reasoning?: string }) {
  const [open, setOpen] = useState(false);
  const [brief, setBrief] = useState(false);
  const a = parseArgs(tool.args);
  const steps = tool.children.filter((c) => c.kind === "tool").length;
  const asking = pendingPermission(tool.children);
  return (
    <div>
      <Line open={open} onToggle={() => setOpen(!open)} busy={tool.status === "running"}>
        {toolLabel(tool.name)}
        <span className="ml-2 text-faint">
          {str(a.description)}
          {steps > 0 && ` · ${steps} action${steps > 1 ? "s" : ""}`}
        </span>
        {failures([tool])}
      </Line>
      {/* Replié, il montre quand même la demande qui le bloque. */}
      {!open && asking && (
        <div className="mt-2">
          <PermissionCard tool={asking} />
        </div>
      )}
      {open && (
        <div className={`${UNDER} space-y-3 text-muted`}>
          {reasoning && <ReasoningLine text={reasoning} streaming={false} />}
          <div>
            <Line open={brief} onToggle={() => setBrief(!brief)}>
              Consigne
            </Line>
            {brief && <div className="mt-1 text-xs whitespace-pre-wrap selectable">{str(a.prompt)}</div>}
          </div>
          {tool.children.length > 0 && <BlockList blocks={tool.children} nested />}
          {tool.result != null && (
            <div>
              <div className={`label mb-1 ${tool.isError ? "text-bad" : ""}`}>{tool.isError ? "Rapport · échec" : "Rapport"}</div>
              <div className="md selectable text-sm text-fg">
                <Markdown text={tool.result} />
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
