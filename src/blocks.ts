// Transforme les messages enregistrés et les événements en direct en « blocs » affichables.
// Les vues sont modifiées sur place (rapide pendant le streaming) ; l'interface
// se redessine via un compteur de version.

import type { ContextUsage, EventEnvelope, SessionData, Stats, TodoItem } from "./api";

export interface PermissionAsk {
  requestId: string;
  title: string;
  detail: string;
  resolved: boolean | null; // null = en attente
}

export type Block =
  | { kind: "user"; text: string; attachments: string[] }
  | { kind: "assistant"; text: string; reasoning: string; streaming: boolean }
  | {
      kind: "tool";
      id: string;
      name: string;
      args: string;
      result: string | null;
      isError: boolean;
      status: "running" | "done" | "error";
      permission: PermissionAsk | null;
      children: Block[];
    }
  | { kind: "error"; message: string }
  | { kind: "notice"; message: string }
  | { kind: "summary"; text: string; covered: number; pending: boolean };

export type ToolBlock = Extract<Block, { kind: "tool" }>;

export interface SessionView {
  blocks: Block[];
  plan: TodoItem[];
  running: boolean;
  usage: ContextUsage | null;
  stats: Stats | null;
  instructions: string | null;
  /** Heure du dernier résumé du contexte vu dans cette fenêtre. */
  lastCompaction: number | null;
}

export function emptyView(): SessionView {
  return { blocks: [], plan: [], running: false, usage: null, stats: null, instructions: null, lastCompaction: null };
}

export function findTool(blocks: Block[], id: string): ToolBlock | null {
  for (const b of blocks) {
    if (b.kind !== "tool") continue;
    if (b.id === id) return b;
    const inner = findTool(b.children, id);
    if (inner) return inner;
  }
  return null;
}

function target(view: SessionView, parent: string | null): Block[] {
  if (!parent) return view.blocks;
  return findTool(view.blocks, parent)?.children ?? view.blocks;
}

function lastStreaming(list: Block[]) {
  const last = list.at(-1);
  return last?.kind === "assistant" && last.streaming ? last : null;
}

function newTool(id: string, name: string, args: string): ToolBlock {
  return { kind: "tool", id, name, args, result: null, isError: false, status: "running", permission: null, children: [] };
}

export function fromStored({ messages, plan, running, usage, instructions }: SessionData): SessionView {
  const view: SessionView = { ...emptyView(), plan, running, usage, instructions };
  for (const { parent, message: m } of messages) {
    const list = target(view, parent);
    if (m.is_summary) {
      list.push({ kind: "summary", text: m.content.replace(/^\[[^\]]*\]\s*/, ""), covered: 0, pending: false });
    } else if (m.role === "user") {
      if (!parent) list.push({ kind: "user", text: m.content, attachments: m.attachments ?? [] });
    } else if (m.role === "assistant") {
      if (m.content.trim()) list.push({ kind: "assistant", text: m.content, reasoning: "", streaming: false });
      for (const tc of m.tool_calls ?? []) list.push(newTool(tc.id, tc.name, tc.arguments));
    } else if (m.role === "tool" && m.tool_call_id) {
      const t = findTool(view.blocks, m.tool_call_id);
      if (t) {
        t.result = m.content;
        t.isError = !!m.is_error;
        t.status = m.is_error ? "error" : "done";
      }
    }
  }
  if (!running) closeRunning(view.blocks);
  return view;
}

function closeRunning(blocks: Block[]) {
  for (const b of blocks) {
    if (b.kind === "assistant") b.streaming = false;
    if (b.kind === "tool") {
      if (b.status === "running") {
        b.status = "error";
        b.isError = true;
        b.result ??= "Interrompu.";
      }
      if (b.permission && b.permission.resolved === null) b.permission.resolved = false;
      closeRunning(b.children);
    }
  }
}

export function applyEvent(view: SessionView, env: EventEnvelope) {
  const ev = env.event;
  const list = target(view, env.parent);
  switch (ev.type) {
    case "turn_start":
      view.running = true;
      break;
    case "text_delta": {
      const last = lastStreaming(list);
      if (last) last.text += ev.text;
      else list.push({ kind: "assistant", text: ev.text, reasoning: "", streaming: true });
      break;
    }
    case "reasoning_delta": {
      const last = lastStreaming(list);
      if (last) last.reasoning += ev.text;
      else list.push({ kind: "assistant", text: "", reasoning: ev.text, streaming: true });
      break;
    }
    case "clear_text": {
      const last = lastStreaming(list);
      if (last) last.text = "";
      break;
    }
    case "assistant_end": {
      const last = lastStreaming(list);
      if (last) {
        last.streaming = false;
        if (!last.text.trim() && !last.reasoning.trim()) list.pop();
      }
      break;
    }
    case "tool_call":
      list.push(newTool(ev.id, ev.name, ev.arguments));
      break;
    case "tool_result": {
      const t = findTool(view.blocks, ev.id);
      if (t) {
        t.result = ev.content;
        t.isError = ev.is_error;
        t.status = ev.is_error ? "error" : "done";
      }
      break;
    }
    case "permission_request": {
      const tool = [...list].reverse().find((b): b is ToolBlock => b.kind === "tool" && b.status === "running");
      if (tool) tool.permission = { requestId: ev.request_id, title: ev.title, detail: ev.detail, resolved: null };
      break;
    }
    case "permission_resolved": {
      const visit = (blocks: Block[]) => {
        for (const b of blocks) {
          if (b.kind !== "tool") continue;
          if (b.permission?.requestId === ev.request_id) b.permission.resolved = ev.allowed;
          visit(b.children);
        }
      };
      visit(view.blocks);
      break;
    }
    case "plan":
      view.plan = ev.items;
      break;
    case "usage":
      view.usage = ev.usage;
      break;
    case "stats":
      view.stats = ev.stats;
      break;
    case "compacting":
      list.push({ kind: "summary", text: "", covered: 0, pending: true });
      break;
    case "compacted": {
      view.lastCompaction = Date.now();
      const pending = [...list].reverse().find((b) => b.kind === "summary" && b.pending);
      if (pending && pending.kind === "summary") {
        pending.text = ev.summary;
        pending.covered = ev.covered;
        pending.pending = false;
      } else list.push({ kind: "summary", text: ev.summary, covered: ev.covered, pending: false });
      break;
    }
    case "error":
      dropPendingSummaries(view.blocks);
      view.blocks.push({ kind: "error", message: ev.message });
      break;
    case "notice":
      list.push({ kind: "notice", message: ev.message });
      break;
    case "turn_end":
      view.running = false;
      dropPendingSummaries(view.blocks);
      closeRunning(view.blocks);
      break;
  }
}

function dropPendingSummaries(blocks: Block[]) {
  for (let i = blocks.length - 1; i >= 0; i--) {
    const b = blocks[i];
    if (b.kind === "summary" && b.pending) blocks.splice(i, 1);
    else if (b.kind === "tool") dropPendingSummaries(b.children);
  }
}

/** Une demande d'autorisation en attente, où qu'elle soit dans l'arbre. */
export function hasPendingPermission(blocks: Block[]): boolean {
  return blocks.some(
    (b) => b.kind === "tool" && (b.permission?.resolved === null || hasPendingPermission(b.children)),
  );
}
