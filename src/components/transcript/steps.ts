// Les étapes d'un tour fini (réflexions, phrases intermédiaires, outils) se replient en une ligne :
// ce qui reste visible, et ce que dit cette ligne.
import type { Block, ToolBlock } from "../../blocks";

const plural = (n: number, one: string, many: string) => (n === 0 ? null : `${n} ${n > 1 ? many : one}`);

/** « 4 fichiers lus, 2 recherches, 3 commandes » : ce que des outils ont fait, par sorte. */
export function toolParts(tools: ToolBlock[]): string[] {
  const count = (...names: string[]) => tools.filter((t) => names.includes(t.name)).length;
  const known = ["read_file", "find_files", "grep", "search_docs", "list_dir", "bash", "edit_file", "write_file", "task", "todo_write"];
  const family = (prefix: string) => tools.filter((t) => t.name.startsWith(prefix)).length;
  return [
    plural(count("read_file"), "fichier lu", "fichiers lus"),
    plural(count("find_files", "grep", "search_docs"), "recherche", "recherches"),
    plural(count("list_dir"), "dossier parcouru", "dossiers parcourus"),
    plural(count("bash"), "commande", "commandes"),
    plural(count("edit_file", "write_file"), "modification", "modifications"),
    plural(count("task"), "sous-agent", "sous-agents"),
    plural(family("browser_"), "action dans le navigateur", "actions dans le navigateur"),
    plural(family("computer_"), "action à l'écran", "actions à l'écran"),
    plural(family("server_"), "action sur un serveur", "actions sur un serveur"),
    plural(family("mcp__"), "appel de connecteur", "appels de connecteur"),
    plural(tools.filter((t) => !known.includes(t.name) && !/^(mcp__|browser_|computer_|server_)/.test(t.name)).length, "autre outil", "autres outils"),
  ].filter((p): p is string => p != null);
}

/**
 * Sépare un tour fini en étapes (repliées) et en ce qui reste affiché : la réponse finale, et les
 * erreurs ou avis qui la suivent. Rien n'est replié s'il y a moins de deux outils : la ligne ne ferait rien gagner.
 */
export function splitTurn<T extends { block: Block }>(items: T[]): { steps: T[]; shown: T[] } {
  let cut = items.length;
  while (cut > 0 && ["error", "notice"].includes(items[cut - 1].block.kind)) cut--;
  const answer = items[cut - 1]?.block;
  if (answer?.kind === "assistant" && answer.text.trim()) cut--;
  const steps = items.slice(0, cut);
  if (steps.filter((i) => i.block.kind === "tool").length < 2) return { steps: [], shown: items };
  return { steps, shown: items.slice(cut) };
}

/**
 * Rattache une réflexion sans texte à l'outil qui la suit, au lieu de lui laisser sa ligne : le bloc
 * disparaît et l'outil porte la réflexion. Une réflexion en cours, ou que rien ne suit, reste un bloc.
 */
export function attachReasoning<T extends { block: Block }>(items: T[]): (T & { reasoning?: string })[] {
  const out: (T & { reasoning?: string })[] = [];
  let carried: string[] = [];
  items.forEach((item, i) => {
    const b = item.block;
    const alone = b.kind === "assistant" && !b.streaming && !b.text.trim() && b.reasoning.trim();
    if (alone && items[i + 1]?.block.kind === "tool") {
      carried.push(b.reasoning.trim());
      return;
    }
    out.push(carried.length ? { ...item, reasoning: carried.join("\n\n") } : item);
    carried = [];
  });
  return out;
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

/** Lignes qu'une lecture a rendues (« 98-108 »), d'après les numéros de ligne de son résultat. */
export function readLines(result: string | null): string {
  const nums = [...(result ?? "").matchAll(/^ *(\d+)\t/gm)].map((m) => m[1]);
  if (nums.length === 0) return "—";
  return nums.length === 1 ? nums[0] : `${nums[0]}-${nums[nums.length - 1]}`;
}

/** Les fichiers lus d'un tour, dans l'ordre, avec les lignes rendues. Les lectures en erreur n'y sont pas. */
export function filesRead(tools: ToolBlock[]): { id: string; path: string; lines: string }[] {
  return tools
    .filter((t) => t.name === "read_file" && t.status === "done" && !t.isError)
    .map((t) => {
      let path = "";
      try {
        const a = JSON.parse(t.args);
        if (typeof a?.path === "string") path = a.path;
      } catch {
        /* arguments illisibles : la lecture est sautée */
      }
      return { id: t.id, path, lines: readLines(t.result) };
    })
    .filter((r) => r.path);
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
