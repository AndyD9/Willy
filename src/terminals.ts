// Terminaux xterm.js de l'app : le shell d'une session (TerminalPanel) et le CLI d'un agent
// (AgentTerminal). Chacun est gardé en mémoire quand on change de session ou qu'on le masque.
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { api } from "./api";
import { follow } from "./backend";
import { onThemeChange } from "./theme";

export interface TermEntry {
  term: Terminal;
  fit: FitAddon;
  el: HTMLDivElement;
  /** Id du terminal côté Rust ; null tant qu'il n'est pas lancé, ou après sa fin. */
  id: string | null;
  opened: boolean;
  /** Un lancement est en cours : ne pas en démarrer un second. */
  starting: boolean;
  /** Appelé quand le programme du terminal se termine. */
  onExit: () => void;
}

/** Terminaux par clé (`shell:<session>`, `agent:<session>`). */
const entries = new Map<string, TermEntry>();
const byId = new Map<string, TermEntry>();
/**
 * Sortie arrivée avant que l'interface connaisse l'id de son terminal (l'événement peut devancer
 * la réponse de la commande qui l'ouvre) : gardée pour lui, sur quelques terminaux au plus.
 */
const early = new Map<string, Uint8Array[]>();
const EARLY_TERMINALS = 8;
/** Terminaux finis avant que l'interface connaisse leur id, pour la même raison. */
const ended = new Set<string>();

export function decode(b64: string) {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

follow<{ id: string; data: string }>("term", ({ id, data: b64 }) => {
  const data = decode(b64);
  const e = byId.get(id);
  if (e) return e.term.write(data);
  const kept = early.get(id);
  if (kept) return void kept.push(data);
  if (early.size >= EARLY_TERMINALS) early.delete(early.keys().next().value!);
  early.set(id, [data]);
});
follow("term-exit", (id) => {
  const e = byId.get(id);
  if (e) return exit(e, id);
  if (ended.size >= EARLY_TERMINALS) ended.delete(ended.values().next().value!);
  ended.add(id);
});

function exit(e: TermEntry, id: string) {
  byId.delete(id);
  // Relancé entre-temps : c'est un autre programme.
  if (e.id !== id) return;
  e.id = null;
  e.onExit();
}

/** Couleur du thème (index.css), pour que le terminal suive les mêmes tokens. */
const token = (name: string) => getComputedStyle(document.documentElement).getPropertyValue(`--color-${name}`).trim();

/** Couleurs du terminal, prises dans le thème affiché. */
function termTheme() {
  return {
    background: token("bg"),
    foreground: token("fg"),
    cursor: token("fg"),
    selectionBackground: token("fg") + "33",
    black: token("raised"),
    brightBlack: token("faint"),
    white: token("muted"),
    brightWhite: token("fg"),
  };
}

// Les terminaux ouverts suivent le passage du clair au sombre.
onThemeChange(() => {
  const theme = termTheme();
  for (const e of entries.values()) e.term.options.theme = theme;
});

/** Le terminal de cette clé, créé au besoin. `onExit` n'est pris qu'à la création. */
export function entryFor(key: string, onExit: (e: TermEntry) => void): TermEntry {
  const existing = entries.get(key);
  if (existing) return existing;
  const term = new Terminal({
    fontFamily: '"JetBrains Mono Variable", "SF Mono", Menlo, monospace',
    fontSize: 12,
    lineHeight: 4 / 3, // 16px : reste sur la grille de 4px
    cursorBlink: true,
    allowProposedApi: true,
    scrollback: 5000,
    theme: termTheme(),
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  const el = document.createElement("div");
  el.style.height = "100%";
  el.style.width = "100%";
  const e: TermEntry = { term, fit, el, id: null, opened: false, starting: false, onExit: () => onExit(e) };
  term.onData((d) => {
    if (e.id) api.termWrite(e.id, d);
  });
  term.onResize(({ cols, rows }) => {
    if (e.id) api.termResize(e.id, cols, rows);
  });
  entries.set(key, e);
  return e;
}

/** Relie l'entrée au terminal `id` qui vient d'être ouvert, avec la sortie arrivée avant. */
export function bind(e: TermEntry, id: string) {
  e.id = id;
  byId.set(id, e);
  for (const data of early.get(id) ?? []) e.term.write(data);
  early.delete(id);
  // Une fois que celui qui l'ouvre a noté qu'il tourne.
  if (ended.delete(id)) setTimeout(() => exit(e, id));
}

/** Arrête le programme du terminal, sans toucher à ce qui est affiché. */
export function stop(e: TermEntry) {
  if (!e.id) return;
  api.termClose(e.id);
  byId.delete(e.id);
  e.id = null;
}

/** Ferme et oublie le terminal de cette clé (session supprimée). */
export function dispose(key: string) {
  const e = entries.get(key);
  if (!e) return;
  stop(e);
  e.term.dispose();
  entries.delete(key);
}

/** Affiche le terminal dans `container` et le garde à sa taille. Renvoie de quoi le retirer. */
export function mount(e: TermEntry, container: HTMLElement) {
  container.appendChild(e.el);
  if (!e.opened) {
    e.term.open(e.el);
    e.opened = true;
  }
  const doFit = () => {
    try {
      e.fit.fit();
    } catch {
      /* panneau pas encore mesuré */
    }
  };
  doFit();
  e.term.focus();
  const ro = new ResizeObserver(doFit);
  ro.observe(container);
  return () => {
    ro.disconnect();
    if (e.el.parentNode === container) container.removeChild(e.el);
  };
}
