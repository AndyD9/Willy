// Petites fonctions et constantes de l'écran principal.
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import type { AgentInfo, AgentStatus, Changes, FileChange, PermissionMode, Session } from "./api";
import { authorOf, hasPendingPermission, type Block, type SessionView } from "./blocks";

export const MODES: { value: PermissionMode; label: string; hint: string }[] = [
  { value: "manual", label: "Manuel", hint: "Demande avant chaque modification et chaque commande" },
  { value: "auto", label: "Auto", hint: "Modifie les fichiers seul, demande avant les commandes" },
  { value: "full", label: "Tout autoriser", hint: "Ne demande jamais" },
  {
    value: "yolo",
    label: "Yolo",
    hint: "Autonome : ne pose aucune question, enchaîne plan, sous-agents et vérifications, puis fait un résumé",
  },
];

export type Draft = { text: string; attachments: string[] };

export function hostOf(url: string) {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

/** Notification système, si l'utilisateur l'a permise (demandée à la première). */
export async function notify(title: string, body: string) {
  try {
    let ok = await isPermissionGranted();
    if (!ok) ok = (await requestPermission()) === "granted";
    if (ok) sendNotification({ title, body });
  } catch {
    /* notifications indisponibles */
  }
}

/** Une ligne pour résumer la fin d'un tour : l'erreur, ou le début de la dernière réponse. */
export function turnSummary(blocks: Block[]) {
  for (let i = blocks.length - 1; i >= 0; i--) {
    const b = blocks[i];
    if (b.kind === "error") return `Erreur : ${b.message}`;
    if (b.kind === "assistant" && b.text.trim()) {
      const line = b.text.trim().split("\n")[0].replace(/[#*`_>]/g, "").trim();
      return line.length > 140 ? line.slice(0, 140) + "…" : line;
    }
    if (b.kind === "user") break;
  }
  return "Tour terminé.";
}

/** Ancienneté courte d'une date (ms) : « à l'instant », « 12 min », « 3 h », « 2 j ». */
export function ago(ms: number) {
  const s = (Date.now() - ms) / 1000;
  if (s < 60) return "à l'instant";
  if (s < 3600) return `${Math.floor(s / 60)} min`;
  if (s < 86400) return `${Math.floor(s / 3600)} h`;
  return `${Math.floor(s / 86400)} j`;
}

/** Groupe de la liste des sessions selon le jour de la dernière activité, par rapport à `now`. */
export function dayGroup(ms: number, now = Date.now()) {
  const start = new Date(now);
  start.setHours(0, 0, 0, 0);
  const day = 86400000;
  if (ms >= start.getTime()) return "Aujourd'hui";
  if (ms >= start.getTime() - day) return "Hier";
  if (ms >= start.getTime() - 6 * day) return "Cette semaine";
  return "Plus ancien";
}

/** Heure d'une activité du jour (« 14:05 »), sinon son âge (« 3 j »). */
export function clockOrAgo(ms: number, now = Date.now()) {
  const d = new Date(ms);
  const today = new Date(now).toDateString() === d.toDateString();
  return today ? d.toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit" }) : ago(ms);
}

/** La même, en phrase : « à l'instant », « il y a 12 min ». */
export function since(ms: number) {
  const a = ago(ms);
  return a === "à l'instant" ? a : `il y a ${a}`;
}

/** Temps de travail d'une session : « 42 s », « 12 min », « 1 h 05 ». Vide sous la seconde. */
export function formatWork(ms: number) {
  const s = Math.floor(ms / 1000);
  if (s < 1) return "";
  if (s < 60) return `${s} s`;
  const min = Math.floor(s / 60);
  if (min < 60) return `${min} min`;
  return `${Math.floor(min / 60)} h ${String(min % 60).padStart(2, "0")}`;
}

export function formatTokens(n: number) {
  return n >= 1000 ? `${(n / 1000).toFixed(n >= 10000 ? 0 : 1)}k` : String(n);
}

/** Estimation « ≈ 1.2k tokens » d'un texte de `chars` caractères, au ratio que Willy prend avant d'avoir mesuré. */
export function approxTokens(chars: number) {
  return `≈ ${formatTokens(Math.round(chars / 3.5))} tokens`;
}

/** « 1 fichier », « 3 fichiers ». */
export function files(n: number) {
  return `${n} fichier${n > 1 ? "s" : ""}`;
}

/** Ce que le fil dit des fichiers après un retour en arrière ; rien si aucun n'était à restaurer. */
export function restoredNote(restored: string[], failed: string[]) {
  const parts = [];
  if (restored.length) parts.push(`${files(restored.length)} remis dans ${restored.length > 1 ? "leur" : "son"} état d'avant : ${restored.join(", ")}.`);
  if (failed.length) parts.push(`Pas pu restaurer : ${failed.join(", ")}.`);
  return parts.join(" ");
}

/** Ajoute un message à celui déjà en file : textes à la suite, pièces jointes sans doublon. */
export function queueDraft(cur: Draft | undefined, text: string, attachments: string[]): Draft {
  return cur
    ? { text: [cur.text, text].filter(Boolean).join("\n\n"), attachments: [...new Set([...cur.attachments, ...attachments])] }
    : { text, attachments };
}

/** Ce qu'on perd en reprenant la conversation `n` messages plus haut : « le message envoyé depuis et ses réponses ». */
export function later(n: number) {
  return n === 1 ? "le message envoyé depuis et ses réponses" : `les ${n} messages envoyés depuis et leurs réponses`;
}

/**
 * Rejouer un message demande-t-il un choix avant d'agir ? Oui dès qu'il y a quelque chose à perdre
 * ou à décider : des échanges plus récents, ou des fichiers que Willy peut remettre en état. Rejouer
 * le dernier message sans fichier touché se refait, comme « Réessayer ».
 */
export function replayNeedsChoice(back: number, restorable: string[]) {
  return back > 0 || restorable.length > 0;
}

/** Ce que rejouer un message retire du fil, `back` messages plus haut que le dernier. */
export function replayLoss(back: number) {
  return back === 0 ? "Willy retire du fil la réponse à ce message." : `Willy retire du fil ${later(back)}.`;
}

/** Longueur maximale d'un passage cité : le modèle a déjà la réponse entière dans son contexte. */
const QUOTE_MAX = 1200;

/** Ajoute `passage` en citation Markdown à la fin de `text`, prêt à recevoir la réponse en dessous. */
export function appendQuote(text: string, passage: string) {
  const t = passage.trim();
  const clipped = t.length > QUOTE_MAX ? t.slice(0, QUOTE_MAX).trimEnd() + " […]" : t;
  const quote = clipped
    .split("\n")
    .map((l) => (l.trim() ? `> ${l}` : ">"))
    .join("\n");
  const before = text.trimEnd();
  return `${before ? before + "\n\n" : ""}${quote}\n\n`;
}

function findSession(sessions: Record<string, Session[]>, sessionId: string) {
  return Object.values(sessions)
    .flat()
    .find((s) => s.id === sessionId);
}

/** Titre d'une session, pour les notifications. */
export function sessionTitle(sessions: Record<string, Session[]>, sessionId: string) {
  return findSession(sessions, sessionId)?.title ?? "Willy";
}

/** Qui répond dans une session, pour les notifications : Willy, ou l'agent CLI qui la mène. */
export function speakerName(sessions: Record<string, Session[]>, agents: AgentInfo[], sessionId: string) {
  const agent = findSession(sessions, sessionId)?.agent;
  return agent ? agentName(agents, agent) : "Willy";
}

/** Projets dont la liste contient la session. */
export function projectsOf(sessions: Record<string, Session[]>, sessionId: string): string[] {
  return Object.entries(sessions)
    .filter(([, list]) => list.some((s) => s.id === sessionId))
    .map(([pid]) => pid);
}

/**
 * Fichier cité par un outil, relatif à `base` (dossier de la session) ou absolu : son chemin
 * relatif s'il fait partie des modifications (pour montrer son diff), sinon son chemin complet, à ouvrir
 * dans l'éditeur ou à montrer dans le Finder.
 */
export function locateFile(
  path: string,
  base: string,
  changed: FileChange[] | undefined,
): { diff: string } | { path: string } {
  // Sous Windows, on compare avec des « / » (comme git) et sans tenir compte de la casse ; le
  // chemin à montrer reste en « \ ». Ailleurs, « \ » est un caractère comme un autre.
  const win = /^[a-zA-Z]:[\\/]/.test(base);
  const norm = (p: string) => (win ? p.replace(/\\/g, "/") : p);
  const same = (a: string, b: string) => (win ? a.toLowerCase() === b.toLowerCase() : a === b);
  const root = norm(base).replace(/\/+$/, "");
  const p = norm(path);
  const isAbs = /^([a-zA-Z]:\/|\/)/.test(p);
  const abs = isAbs ? p : `${root}/${p.replace(/^\.\//, "")}`;
  const rel = same(abs.slice(0, root.length + 1), root + "/") ? abs.slice(root.length + 1) : null;
  if (rel && changed?.some((f) => f.path === rel)) return { diff: rel };
  const shown = abs === `${root}/.` ? root : abs;
  return { path: win ? shown.replace(/\//g, "\\") : shown };
}

/**
 * Sessions qui travaillent, et celles qui attendent ton accord. Une session menée par un agent CLI
 * travaille tant que son CLI écrit ; quand il attend, c'est la marque « non lue » qui le signale.
 */
export function sessionStatus(views: Map<string, SessionView>, agents: Record<string, AgentStatus> = {}) {
  const running = new Set<string>();
  const waiting = new Set<string>();
  for (const [id, v] of views) {
    if (v.running) running.add(id);
    if (hasPendingPermission(v.blocks)) waiting.add(id);
  }
  for (const [id, status] of Object.entries(agents)) if (status === "working") running.add(id);
  return { running, waiting };
}

/** Les sessions lancées ensemble sur la même demande que `session`, elle comprise, de la plus ancienne à la plus récente. */
export function batchOf(sessions: Record<string, Session[]>, session: Session): Session[] {
  if (!session.batch) return [];
  return (sessions[session.project_id] ?? [])
    .filter((s) => s.batch === session.batch)
    .sort((a, b) => a.created_at - b.created_at || a.id.localeCompare(b.id));
}

/** Fichiers touchés, lignes ajoutées et retirées. */
export function changeTotals(changes: Changes | null | undefined) {
  const files = changes?.files ?? [];
  return { files: files.length, added: files.reduce((n, f) => n + f.added, 0), removed: files.reduce((n, f) => n + f.removed, 0) };
}

/** L'agent converse-t-il dans le fil de Willy (sinon : dans son terminal seulement) ? */
export function agentChats(agents: AgentInfo[], id: string | null) {
  return !!id && !!agents.find((a) => a.id === id)?.chat;
}

/**
 * Agents CLI qui peuvent prendre la conversation maintenant : tous tant qu'elle est vide ; ensuite
 * ceux qui conversent dans le fil (Willy leur raconte ce qu'ils ont manqué), et celui qui a donné
 * la dernière réponse (il n'a rien manqué).
 */
export function takeOverAgents(blocks: Block[], installed: AgentInfo[]) {
  if (blocks.length === 0) return installed;
  const author = lastAuthor(blocks);
  return installed.filter((a) => a.chat || a.id === author);
}

/**
 * Confier la conversation à cet agent CLI lui en envoie-t-il une partie qu'il n'a pas vue ? Oui dès
 * qu'elle a avancé sans lui : c'est ce qui sort de la machine, à confirmer avant.
 */
export function sharesHistory(blocks: Block[], agent: string) {
  return blocks.length > 0 && lastAuthor(blocks) !== agent;
}

/** Agent CLI qui a donné la dernière réponse du fil (null : le modèle local, ou personne encore). */
export function lastAuthor(blocks: Block[]) {
  const last = [...blocks].reverse().find((b) => b.kind !== "user" && b.kind !== "summary");
  return last ? authorOf(last) : null;
}

/** Nom affiché d'un agent CLI (son id s'il a disparu des réglages). */
export function agentName(agents: AgentInfo[], id: string) {
  return agents.find((a) => a.id === id)?.name ?? id;
}

/** Badge du Dock : sessions qui attendent ton accord, plus celles qui ont fini sans être vues. */
export function badgeCount(waiting: Set<string>, unread: Set<string>) {
  return waiting.size + [...unread].filter((id) => !waiting.has(id)).length;
}
