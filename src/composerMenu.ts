import type { McpServerStatus, Skill } from "./api";

/**
 * Menus de la zone de saisie : « / » pour les commandes et les skills, « @ » pour les connecteurs MCP
 * et les fichiers du projet. Ils s'ouvrent n'importe où dans le texte (en début de ligne ou après un
 * blanc), et ce qu'on y choisit s'insère au curseur sans toucher au reste.
 */

export type Sigil = "/" | "@";

/**
 * Le mot que le curseur est en train de taper après un déclencheur : de `start` (le déclencheur) à
 * `end`, le curseur. Ce qui suit le curseur n'en fait pas partie, même collé : « @fi|chier » tapé
 * juste devant un mot ne doit pas manger ce mot.
 */
export interface Trigger {
  sigil: Sigil;
  query: string;
  start: number;
  end: number;
}

export interface MenuItem {
  kind: "command" | "skill" | "connector" | "file";
  /** Ce que la ligne affiche, et sa clé. */
  label: string;
  hint?: string;
  /** Texte mis à la place du mot tapé ; vide pour un fichier, qui part en pièce jointe. */
  insert: string;
}

export interface Command {
  name: string;
  hint: string;
  /** La commande prend une suite : une espace la suit une fois choisie. */
  arg: boolean;
}

/** Après « @ », un chemin peut contenir des « / » ; après « / », un nouveau « / » ferme le menu (un chemin absolu). */
const PATTERNS: Record<Sigil, RegExp> = {
  "@": /(^|\s)@([^\s@]*)$/,
  "/": /(^|\s)\/([^\s/@]*)$/,
};

/** Le déclencheur sous le curseur, s'il y en a un parmi `sigils`. */
export function triggerAt(text: string, caret: number, sigils: Sigil[]): Trigger | null {
  const before = text.slice(0, caret);
  for (const sigil of sigils) {
    const m = PATTERNS[sigil].exec(before);
    if (!m) continue;
    return { sigil, query: m[2], start: caret - m[2].length - 1, end: caret };
  }
  return null;
}

/** Le déclencheur est le premier mot du message : seules les commandes de Willy s'y écrivent. */
export function atMessageStart(text: string, t: Trigger) {
  return text.slice(0, t.start).trim() === "";
}

/**
 * Remplace le mot du déclencheur par `value`, suivi d'une espace s'il n'y en a pas déjà une, et renvoie
 * le texte et la place du curseur, juste après. Avec `value` vide, le mot disparaît sans laisser deux
 * espaces à la suite.
 */
export function insertAt(text: string, t: Trigger, value: string): { text: string; caret: number } {
  const before = text.slice(0, t.start);
  let after = text.slice(t.end);
  if (!value) {
    if ((before === "" || /\s$/.test(before)) && / /.test(after[0] ?? "")) after = after.slice(1);
    return { text: before + after, caret: before.length };
  }
  const spaced = /^\s/.test(after) ? after : " " + after;
  return { text: before + value + spaced, caret: before.length + value.length + 1 };
}

const MAX_ITEMS = 8;

/** Ceux dont le nom commence par la saisie, puis ceux qui la contiennent ailleurs. */
function matching<T>(list: T[], name: (x: T) => string, query: string): T[] {
  const q = query.toLowerCase();
  const starts = list.filter((x) => name(x).toLowerCase().startsWith(q));
  const inside = list.filter((x) => !starts.includes(x) && name(x).toLowerCase().includes(q));
  return [...starts, ...inside];
}

/**
 * Après « / » : les commandes de Willy en tête du message seulement (elles en sont tout le contenu),
 * puis les skills, que l'on peut citer partout. Un skill qui porte le nom d'une commande la remplace.
 */
export function slashItems(query: string, atStart: boolean, commands: Command[], skills: Skill[]): MenuItem[] {
  const skillNames = new Set(skills.map((s) => s.name));
  const cmds = atStart ? commands.filter((c) => !skillNames.has(c.name.slice(1))) : [];
  return [
    ...matching(cmds, (c) => c.name.slice(1), query).map(
      (c): MenuItem => ({ kind: "command", label: c.name, hint: c.hint, insert: c.name }),
    ),
    ...matching(skills, (s) => s.name, query).map(
      (s): MenuItem => ({ kind: "skill", label: `/${s.name}`, hint: s.description, insert: `/${s.name}` }),
    ),
  ].slice(0, MAX_ITEMS);
}

/** Ce que la ligne d'un connecteur dit de lui : ses outils s'il est prêt, sinon ce qui l'empêche de l'être. */
function connectorHint(s: McpServerStatus) {
  if (s.state === "prêt") return `Connecteur MCP · ${s.tools.length} outil${s.tools.length > 1 ? "s" : ""}`;
  if (s.state === "arrêté" || s.state === "démarrage") return "Connecteur MCP";
  return `Connecteur MCP · ${s.state}`;
}

/** Après « @ » : les connecteurs MCP dont le nom correspond, avant les fichiers. */
export function connectorItems(query: string, servers: McpServerStatus[]): MenuItem[] {
  return matching(servers, (s) => s.name, query)
    .slice(0, MAX_ITEMS)
    .map((s) => ({ kind: "connector", label: `@${s.name}`, hint: connectorHint(s), insert: `@${s.name}` }));
}

export function fileItems(paths: string[]): MenuItem[] {
  return paths.map((p) => ({ kind: "file", label: p, insert: "" }));
}

/** Entrée sur une commande sans suite déjà tapée en entier (« /compact ») : elle part telle quelle. */
export function sendsAsTyped(item: MenuItem, t: Trigger, commands: Command[]) {
  return item.kind === "command" && item.label === `/${t.query}` && commands.some((c) => c.name === item.label && !c.arg);
}
