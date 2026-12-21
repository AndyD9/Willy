// Transforme les messages enregistrés et les événements en direct en « blocs » affichables.
// Les vues sont modifiées sur place (rapide pendant le streaming) ; l'interface
// se redessine via un compteur de version.

import type { AgentEnvelope, ContextUsage, Draft, EventEnvelope, Instructions, Proposal, SessionData, Spent, Stats, Supervision, TodoItem } from "./api";
import { visible } from "./visible";

export interface PermissionAsk {
  requestId: string;
  title: string;
  detail: string;
  resolved: boolean | null; // null = en attente
}

/** Le bot qui a produit le bloc ; absent quand il vient de Willy. */
type Authored = { bot?: string };

export type Block =
  | {
      kind: "user";
      text: string;
      attachments: string[];
      origin?: string;
      /** Images jointes, gardées par Willy. */
      images?: string[];
      /** Affiché ici avant d'être enregistré (voir `Draft.sent_id`). */
      sentId?: string;
    }
  | ({ kind: "assistant"; text: string; reasoning: string; streaming: boolean } & Authored)
  | ({
      kind: "tool";
      id: string;
      name: string;
      args: string;
      result: string | null;
      /** Images renvoyées par l'outil (noms de fichiers gardés par Willy). */
      images: string[];
      isError: boolean;
      status: "running" | "done" | "error";
      permission: PermissionAsk | null;
      children: Block[];
    } & Authored)
  | ({ kind: "error"; message: string } & Authored)
  | ({ kind: "notice"; message: string } & Authored)
  | { kind: "summary"; text: string; covered: number; pending: boolean }
  /** Des nouvelles d'une session, dans le salon qui l'a lancée : son titre, comment elle a fini, puis les réponses (`room::news`). */
  | { kind: "report"; proposal: string; text: string };

export type ToolBlock = Extract<Block, { kind: "tool" }>;
export type UserBlock = Extract<Block, { kind: "user" }>;

/** Ce que fait le modèle en ce moment, pour l'indicateur d'avancement. */
export interface Activity {
  phase: "prompt" | "thinking" | "writing" | "tool" | "compacting";
  /** Début de la phase (ms). */
  since: number;
  /** Caractères reçus depuis le début de la phase (pour estimer la vitesse). */
  chars: number;
  /** Outil en cours (nom technique). */
  tool?: string;
  /** llama.cpp : lecture du prompt (tokens). */
  progress?: { processed: number; total: number; cache: number };
  /** L'événement vient d'un sous-agent. */
  sub: boolean;
}

/** Ce qui suit le tour en cours : les bots en attente, et les réponses qu'ils se sont demandées entre eux. */
export interface Round {
  queue: string[];
  used: number;
  max: number;
}

export interface SessionView {
  blocks: Block[];
  plan: TodoItem[];
  /** Passages épinglés par l'utilisateur. */
  pins: string[];
  /** Fichiers modifiés dans la session dont celle-ci est la suite. */
  carriedFiles: string[];
  running: boolean;
  /** Le bot dont c'est le tour ; null hors d'un tour, ou tant que le cœur ne l'a pas dit. */
  bot: string | null;
  /** null : il est seul à répondre. */
  round: Round | null;
  usage: ContextUsage | null;
  stats: Stats | null;
  /** Tokens consommés par la session, bot par bot. */
  spent: Spent[];
  /** Fichiers d'instructions lus pour la session : celui du projet, celui de tous les projets. */
  instructions: Instructions;
  /** Heure du dernier résumé du contexte vu dans cette fenêtre. */
  lastCompaction: number | null;
  activity: Activity | null;
  /** Agent CLI qui pilote la session, s'il y en a un. */
  supervision: Supervision | null;
  /** Les sessions proposées dans ce salon. */
  proposals: Proposal[];
  /** Message écrit pendant le tour : voir `whenQueuedLeaves`. */
  queued: Draft | null;
  /** Dernier événement du cœur compris dans ce fil. */
  seq: number;
  /** Suivie parce qu'un tour y a commencé, sans avoir été ouverte ici : sa fin ne s'annonce pas. */
  quiet: boolean;
}

/** Ce que dit le cœur d'un tour que l'utilisateur a arrêté (src-tauri/src/agent/mod.rs). */
export const STOPPED = "Interrompu.";
/** La même chose, telle qu'on la lit : un arrêt voulu n'est pas une erreur. */
export const STOPPED_LINE = "Arrêté. Le travail déjà fait est gardé.";

/** Qui a écrit un message qui ne vient pas de toi : un réveil de l'Assistant (`WAKE_ORIGIN`, objectives.rs), ou un superviseur. */
export const originLabel = (origin: string) => (origin === "réveil" ? "Réveil programmé" : `Superviseur · ${origin}`);

/** Le bot auteur d'un bloc (null : un bloc qui n'en a pas). */
export function authorOf(block: Block): string | null {
  return "bot" in block ? (block.bot ?? null) : null;
}

/** Un bloc qui n'est de personne : il a sa place à lui dans le fil. */
function isPlain(block: Block) {
  return block.kind === "summary" || block.kind === "report";
}

/** La session que cet appel d'outil propose ou lance : l'id de la proposition est en tête du résultat (`Proposal::told`). Null sinon. */
export function proposedBy(block: Block): string | null {
  if (block.kind !== "tool" || !["propose_session", "start_session"].includes(block.name)) return null;
  return /\[proposal ([\w-]+)\]/.exec(block.result ?? "")?.[1] ?? null;
}

/** Pourquoi la session que cet appel propose attend, quand ça ne va pas de soi : elle écrirait dans le vrai dossier, ou le superviseur l'aurait lancée seul. */
export function waitsFor(tool: ToolBlock, isolated: boolean): string | null {
  if (!isolated) return "Ce dossier n'a pas son propre dépôt git : la session y écrira directement. Rien ne part sans toi.";
  if (tool.name === "start_session") return "Le superviseur a fait tous les lancements permis depuis ton dernier message. Celui-ci t'attend.";
  return null;
}

/** Ce que disent les nouvelles d'une session (`room::news`) : son titre, comment elle a fini, et si elle est allée au bout. */
export function readReport(text: string) {
  const [title, ending = ""] = text.split("\n");
  return { title, ending, done: ending.startsWith("Terminée") };
}

export function emptyView(): SessionView {
  return {
    blocks: [],
    plan: [],
    pins: [],
    carriedFiles: [],
    running: false,
    bot: null,
    round: null,
    usage: null,
    stats: null,
    spent: [],
    instructions: { name: null, clipped: false, sent: 0, global: false, global_clipped: false, global_sent: 0 },
    lastCompaction: null,
    activity: null,
    supervision: null,
    proposals: [],
    queued: null,
    seq: 0,
    quiet: false,
  };
}

function findTool(blocks: Block[], id: string): ToolBlock | null {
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
  return { kind: "tool", id, name, args, result: null, images: [], isError: false, status: "running", permission: null, children: [] };
}

export function fromStored(data: SessionData): SessionView {
  const { messages, plan, pins, running, bot, usage, spent, instructions, supervision, proposals, queued, seq } = data;
  const view: SessionView = {
    ...emptyView(),
    ...{ plan, pins, running, bot, usage, spent, instructions, supervision, proposals, queued, seq },
    carriedFiles: data.carried_files,
  };
  for (const { parent, message: m } of messages) {
    const list = target(view, parent);
    if (m.is_summary) {
      list.push({ kind: "summary", text: m.content.replace(/^\[[^\]]*\]\s*/, ""), covered: 0, pending: false });
    } else if (m.report) {
      list.push({ kind: "report", proposal: m.report, text: m.content });
    } else if (m.role === "user") {
      if (!parent) list.push({ kind: "user", text: m.content, attachments: m.attachments ?? [], origin: m.origin, images: m.images });
    } else if (m.role === "assistant") {
      const by = m.bot ? { bot: m.bot } : {};
      if (m.content.trim()) list.push({ kind: "assistant", text: m.content, reasoning: "", streaming: false, ...by });
      for (const tc of m.tool_calls ?? []) list.push({ ...newTool(tc.id, tc.name, tc.arguments), ...by });
    } else if (m.role === "tool" && m.tool_call_id) {
      const t = findTool(view.blocks, m.tool_call_id);
      if (t) {
        t.result = m.content;
        t.images = m.images ?? [];
        t.isError = !!m.is_error;
        t.status = m.is_error ? "error" : "done";
      }
    }
  }
  if (!running) closeRunning(view.blocks);
  else view.activity = { phase: "prompt", since: Date.now(), chars: 0, sub: false };
  for (const env of data.live) play(view, env);
  return view;
}

function closeRunning(blocks: Block[]) {
  for (const b of blocks) {
    if (b.kind === "assistant") b.streaming = false;
    if (b.kind === "tool") {
      if (b.status === "running") {
        b.status = "error";
        b.isError = true;
        b.result ??= STOPPED;
      }
      if (b.permission && b.permission.resolved === null) b.permission.resolved = false;
      closeRunning(b.children);
    }
  }
}

/** Passe à une nouvelle phase (sans remettre le chrono à zéro si c'est la même). */
function setPhase(view: SessionView, phase: Activity["phase"], sub: boolean, tool?: string) {
  const a = view.activity;
  if (a && a.phase === phase && a.tool === tool && a.sub === sub) return a;
  view.activity = { phase, since: Date.now(), chars: 0, sub, tool };
  return view.activity;
}

function trackActivity(view: SessionView, env: AgentEnvelope) {
  const ev = env.event;
  const sub = env.parent != null;
  switch (ev.type) {
    case "turn_start":
      view.activity = { phase: "prompt", since: Date.now(), chars: 0, sub: false };
      break;
    case "prompt_progress":
      setPhase(view, "prompt", sub).progress = { processed: ev.processed, total: ev.total, cache: ev.cache };
      break;
    case "reasoning_delta":
      setPhase(view, "thinking", sub).chars += ev.text.length;
      break;
    case "text_delta":
      setPhase(view, "writing", sub).chars += ev.text.length;
      break;
    case "tool_call":
      setPhase(view, "tool", sub, ev.name);
      break;
    case "assistant_end":
    case "tool_result":
    case "compacted":
      setPhase(view, "prompt", sub);
      break;
    case "compacting":
      setPhase(view, "compacting", sub);
      break;
    case "turn_end":
      view.activity = null;
      break;
  }
}

/** Ajoute un événement du cœur au fil, sauf s'il y est déjà compris. */
export function applyEvent(view: SessionView, env: EventEnvelope) {
  if (env.seq <= view.seq) return;
  view.seq = env.seq;
  play(view, env);
}

function play(view: SessionView, env: AgentEnvelope) {
  const list = target(view, env.parent);
  trackActivity(view, env);
  // Un événement arrivé après la fin d'un tour ne le rouvre pas.
  if (env.bot && (view.running || env.event.type === "turn_start")) view.bot = env.bot;
  const before = view.blocks.length;
  applyTo(view, list, env);
  if (!env.bot) return;
  for (const b of view.blocks.slice(before)) if (!isPlain(b) && b.kind !== "user") b.bot = env.bot;
}

function applyTo(view: SessionView, list: Block[], env: AgentEnvelope) {
  const ev = env.event;
  switch (ev.type) {
    case "turn_start":
      view.running = true;
      view.round = null;
      break;
    case "round":
      view.round = { queue: ev.queue, used: ev.used, max: ev.max };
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
      // Déjà là si le fil a été lu entre l'enregistrement de l'appel et son lancement.
      if (findTool(view.blocks, ev.id)?.status !== "running") list.push(newTool(ev.id, ev.name, ev.arguments));
      break;
    case "tool_result": {
      const t = findTool(view.blocks, ev.id);
      if (t) {
        t.result = ev.content;
        t.images = ev.images ?? [];
        t.isError = ev.is_error;
        t.status = ev.is_error ? "error" : "done";
      }
      break;
    }
    case "permission_request": {
      const tool =
        (ev.call && findTool(view.blocks, ev.call)) ||
        [...list].reverse().find((b): b is ToolBlock => b.kind === "tool" && b.status === "running");
      if (tool) tool.permission = { requestId: ev.request_id, title: visible(ev.title), detail: visible(ev.detail), resolved: null };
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
    case "user_message": {
      const mine = ev.sent_id ? view.blocks.find((b): b is UserBlock => b.kind === "user" && b.sentId === ev.sent_id) : undefined;
      if (mine) mine.images = ev.images;
      else view.blocks.push({ kind: "user", text: ev.text, attachments: ev.attachments ?? [], origin: ev.origin, images: ev.images });
      break;
    }
    case "queued":
      view.queued = ev.message;
      break;
    case "supervision":
      view.supervision = { by: ev.by, active: ev.active };
      break;
    case "proposal": {
      const at = view.proposals.findIndex((p) => p.id === ev.proposal.id);
      if (at < 0) view.proposals.push(ev.proposal);
      else view.proposals[at] = ev.proposal;
      break;
    }
    case "report":
      view.blocks.push({ kind: "report", proposal: ev.proposal, text: ev.text });
      break;
    case "plan":
      view.plan = ev.items;
      break;
    case "usage":
      view.usage = ev.usage;
      break;
    case "stats":
      view.stats = ev.stats;
      break;
    case "spent":
      view.spent = ev.spent;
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
      view.bot = null;
      view.round = null;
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

/** La première demande d'autorisation en attente, où qu'elle soit dans l'arbre. */
export function pendingPermission(blocks: Block[]): ToolBlock | null {
  for (const b of blocks) {
    if (b.kind !== "tool") continue;
    if (b.permission?.resolved === null) return b;
    const inner = pendingPermission(b.children);
    if (inner) return inner;
  }
  return null;
}

export function hasPendingPermission(blocks: Block[]): boolean {
  return pendingPermission(blocks) != null;
}

/** Le dernier message de l'utilisateur (hors sous-agents). */
export function lastUserBlock(blocks: Block[]) {
  for (let i = blocks.length - 1; i >= 0; i--) {
    const b = blocks[i];
    if (b.kind === "user") return b;
  }
  return null;
}

/**
 * Nombre de messages de l'utilisateur envoyés après `block` (0 : c'est le dernier), pour dire au
 * serveur jusqu'où revenir. null si le bloc n'est plus dans le fil (rechargé depuis).
 */
export function userBlocksAfter(blocks: Block[], block: UserBlock): number | null {
  const at = blocks.indexOf(block);
  return at < 0 ? null : blocks.slice(at + 1).filter((b) => b.kind === "user").length;
}

/** Un message part d'ici : il s'affiche et le tour commence, sans attendre que le cœur l'annonce. */
export function startTurn(view: SessionView, message: Draft) {
  view.blocks.push({ kind: "user", text: message.text, attachments: message.attachments, sentId: message.sent_id });
  view.running = true;
  view.activity = { phase: "prompt", since: Date.now(), chars: 0, sub: false };
}

export type BlockGroup = { kind: "user" | "bot" | "plain"; bot: string | null; items: { block: Block; key: string | number }[] };

/**
 * Regroupe les blocs consécutifs d'un même auteur (texte, outils, erreurs) sous un seul en-tête :
 * un nouveau groupe commence quand un autre bot parle. Un bloc sans auteur reste avec ses voisins.
 */
export function groupBlocks(blocks: Block[]): BlockGroup[] {
  const groups: BlockGroup[] = [];
  blocks.forEach((block, i) => {
    const kind = block.kind === "user" ? "user" : isPlain(block) ? "plain" : "bot";
    const key = block.kind === "tool" ? block.id : i;
    const bot = authorOf(block);
    const last = groups[groups.length - 1];
    if (kind === "bot" && last?.kind === "bot" && (!bot || !last.bot || last.bot === bot)) {
      last.items.push({ block, key });
      last.bot ??= bot;
    } else groups.push({ kind, bot, items: [{ block, key }] });
  });
  return groups;
}
