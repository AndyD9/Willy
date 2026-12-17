// Les étapes d'un tour fini (réflexions, phrases intermédiaires, outils) se replient en une ligne :
// ce qui reste visible, et ce que dit cette ligne.
import { proposedBy, type Block, type ToolBlock } from "../../blocks";

const plural = (n: number, one: string, many: string) => (n === 0 ? null : `${n} ${n > 1 ? many : one}`);

/** « 2 modifications », « 3 commandes »… : ce que des outils ont fait, par sorte, le plus parlant d'abord. */
function toolParts(tools: ToolBlock[]): string[] {
  const count = (...names: string[]) => tools.filter((t) => names.includes(t.name)).length;
  const known = [
    ...["read_file", "find_files", "grep", "search_docs", "list_dir", "bash", "edit_file", "write_file", "task", "todo_write"],
    ...["message_session", "answer_permission", "stop_session", "read_session", "session_changes", "list_sessions"],
  ];
  const family = (prefix: string) => tools.filter((t) => t.name.startsWith(prefix)).length;
  return [
    plural(count("edit_file", "write_file"), "modification", "modifications"),
    plural(count("bash"), "commande", "commandes"),
    plural(count("task"), "sous-agent", "sous-agents"),
    plural(count("message_session"), "message à une session", "messages aux sessions"),
    plural(count("answer_permission"), "demande d'accord traitée", "demandes d'accord traitées"),
    plural(count("stop_session"), "session arrêtée", "sessions arrêtées"),
    plural(count("read_session", "session_changes", "list_sessions"), "coup d'œil aux sessions", "coups d'œil aux sessions"),
    plural(count("read_file"), "fichier lu", "fichiers lus"),
    plural(count("find_files", "grep", "search_docs"), "recherche", "recherches"),
    plural(family("browser_"), "action dans le navigateur", "actions dans le navigateur"),
    plural(family("computer_"), "action à l'écran", "actions à l'écran"),
    plural(family("server_"), "action sur un serveur", "actions sur un serveur"),
    plural(family("mcp__"), "appel de connecteur", "appels de connecteur"),
    plural(count("list_dir"), "dossier parcouru", "dossiers parcourus"),
    plural(tools.filter((t) => !known.includes(t.name) && !/^(mcp__|browser_|computer_|server_)/.test(t.name)).length, "autre outil", "autres outils"),
  ].filter((p): p is string => p != null);
}

/** Sortes d'actions nommées sur une ligne : au-delà, elle ne se lit plus d'un coup d'œil. */
const MAX_PARTS = 3;

/** « 2 modifications, 3 commandes, 4 fichiers lus… » */
export function toolsLabel(tools: ToolBlock[]) {
  const parts = toolParts(tools);
  // Le plan a son panneau : il n'est nommé que s'il n'y a rien d'autre.
  if (parts.length === 0) return "Plan mis à jour";
  return parts.slice(0, MAX_PARTS).join(", ") + (parts.length > MAX_PARTS ? "…" : "");
}

/**
 * Sépare un tour fini en étapes (repliées) et en ce qui reste affiché : la réponse finale, et les
 * erreurs ou avis qui la suivent ; si le bot a proposé une session, aussi la phrase qui l'amène et tout
 * ce qui vient après. Rien n'est replié s'il y a moins de deux outils : la ligne ne ferait rien gagner.
 */
export function splitTurn<T extends { block: Block }>(items: T[]): { steps: T[]; shown: T[] } {
  let cut = items.length;
  while (cut > 0 && ["error", "notice"].includes(items[cut - 1].block.kind)) cut--;
  const answer = items[cut - 1]?.block;
  if (answer?.kind === "assistant" && answer.text.trim()) cut--;
  const offer = items.slice(0, cut).findIndex((i) => proposedBy(i.block) !== null);
  if (offer >= 0) {
    cut = offer;
    const before = items[offer - 1]?.block;
    if (before?.kind === "assistant" && before.text.trim()) cut--;
  }
  const steps = items.slice(0, cut);
  if (steps.filter((i) => i.block.kind === "tool").length < 2) return { steps: [], shown: items };
  return { steps, shown: items.slice(cut) };
}

/** Une action, avec la réflexion qui la précédait. */
export type ActionItem<T> = Omit<T, "block"> & { block: ToolBlock; reasoning?: string };
export type Row<T> = { kind: "actions"; key: string; items: ActionItem<T>[]; thinking: string } | { kind: "one"; item: T & { reasoning?: string } };

/**
 * Réunit les actions qui se suivent : tout outil entre deux phrases, avec les réflexions qui les
 * accompagnent (`thinking` : la dernière, que rien ne suit). Restent à part un sous-agent, qui a sa
 * ligne, et ce qui attend une réponse dans sa carte : une demande d'autorisation, une session proposée.
 */
export function clusterActions<T extends { block: Block; key: string | number }>(items: T[]): Row<T>[] {
  const rows: Row<T>[] = [];
  let actions: ActionItem<T>[] = [];
  let thoughts: T[] = [];
  /** Les réflexions en attente, réunies pour ce qui les suit. */
  const take = () => {
    const text = thoughts.map((t) => (t.block.kind === "assistant" ? t.block.reasoning.trim() : "")).join("\n\n");
    thoughts = [];
    return text;
  };
  const flush = () => {
    if (actions.length > 0) rows.push({ kind: "actions", key: `actions ${actions[0].block.id}`, items: actions, thinking: take() });
    else rows.push(...thoughts.splice(0).map((item) => ({ kind: "one" as const, item })));
    actions = [];
  };
  for (const item of items) {
    const b = item.block;
    if (b.kind === "assistant" && !b.text.trim()) {
      if (b.reasoning.trim()) thoughts.push(item);
    } else if (b.kind === "tool" && b.name !== "task" && b.permission?.resolved !== null && proposedBy(b) === null) {
      const reasoning = take();
      actions.push({ ...item, block: b, ...(reasoning && { reasoning }) });
    } else if (b.kind === "tool") {
      const reasoning = take();
      flush();
      rows.push({ kind: "one", item: reasoning ? { ...item, reasoning } : item });
    } else {
      flush();
      rows.push({ kind: "one", item });
    }
  }
  flush();
  return rows;
}

/** « En bref : … » en tête d'une réponse (le prompt le demande pour les réponses longues). */
const BRIEF = /^(\*\*|__)?(en bref|in short|tl;?dr)(\s*[:：])?(\*\*|__)?(\s*[:：])?[ \t]*/i;

/**
 * Sépare le « En bref » d'une réponse : sa première ligne (la conclusion), le reste de son
 * paragraphe (le détail), puis la suite de la réponse. Null si la réponse ne commence pas ainsi.
 */
export function splitBrief(text: string): { title: string; detail: string; rest: string } | null {
  const start = text.trimStart();
  const m = BRIEF.exec(start);
  if (!m || !(m[3] || m[5])) return null;
  const body = start.slice(m[0].length);
  const end = body.search(/\n[ \t]*\n/);
  const para = (end < 0 ? body : body.slice(0, end)).trim();
  const [first = "", ...more] = para.split("\n");
  const title = first.replace(/(\*\*|__)\s*$/, "").trim();
  if (!title) return null;
  return { title, detail: more.join("\n").trim(), rest: end < 0 ? "" : body.slice(end).trim() };
}

/** Nombre de lignes d'un texte écrit par un outil (sans compter le saut de ligne final). */
function lineCount(v: unknown) {
  return typeof v === "string" && v !== "" ? v.replace(/\n$/, "").split("\n").length : 0;
}

/**
 * Les fichiers écrits ou modifiés pendant un tour, dans l'ordre de la première écriture, avec les
 * lignes ajoutées et retirées d'après les arguments des outils (une réécriture complète ne compte
 * que ses lignes). Les écritures en erreur n'y sont pas.
 */
export function changedFiles(tools: ToolBlock[]): { path: string; added: number; removed: number }[] {
  const byPath = new Map<string, { path: string; added: number; removed: number }>();
  for (const t of tools) {
    if ((t.name !== "write_file" && t.name !== "edit_file") || t.status !== "done" || t.isError) continue;
    let a: Record<string, unknown>;
    try {
      a = JSON.parse(t.args) ?? {};
    } catch {
      continue;
    }
    if (typeof a.path !== "string" || !a.path) continue;
    const row = byPath.get(a.path) ?? { path: a.path, added: 0, removed: 0 };
    if (t.name === "write_file") row.added += lineCount(a.content);
    else {
      row.added += lineCount(a.new_string);
      row.removed += lineCount(a.old_string);
    }
    byPath.set(a.path, row);
  }
  return [...byPath.values()];
}
