// Petites fonctions et constantes de l'écran principal.
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import { ASSISTANT_PROJECT, type AgentInfo, type AgentStatus, type Bot, type FileChange, type Outcome, type PermissionMode, type Project, type Session } from "./api";
import { botOf, leadName } from "./bots";
import { hasPendingPermission, STOPPED, STOPPED_LINE, type Block, type SessionView } from "./blocks";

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

/**
 * Cette session attend-elle l'utilisateur ? Oui si un accord ou une réponse est demandé, ou si un agent
 * s'est arrêté dans son terminal (dans le fil, un tour fini est seulement à lire).
 */
export const awaitsYou = (s: Session, waiting: Set<string>, unread: Set<string>) => waiting.has(s.id) || (unread.has(s.id) && !!s.agent);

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

/** Titre de la notification de fin de tour. */
export function turnEnded(who: string, outcome: Outcome) {
  return `${who} ${{ done: "a terminé", failed: "a échoué", stopped: "s'est arrêté" }[outcome]}`;
}

/** Une ligne pour résumer la fin d'un tour : l'erreur, ou le début de la dernière réponse. */
export function turnSummary(blocks: Block[]) {
  for (let i = blocks.length - 1; i >= 0; i--) {
    const b = blocks[i];
    if (b.kind === "error") return b.message === STOPPED ? STOPPED_LINE : `Erreur : ${b.message}`;
    if (b.kind === "assistant" && b.text.trim()) {
      const line = b.text.trim().split("\n")[0].replace(/[#*`_>]/g, "").trim();
      return line.length > 140 ? line.slice(0, 140) + "…" : line;
    }
    if (b.kind === "user") break;
  }
  return "Tour terminé.";
}

export function formatTokens(n: number, digits = n >= 10000 ? 0 : 1) {
  return n >= 1000 ? `${(n / 1000).toLocaleString("fr-FR", { maximumFractionDigits: digits })}k` : String(n);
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

/** Les sessions où l'on travaille, par projet, et le salon de chacun, qui a sa place à lui dans la barre latérale. */
export function splitRooms(sessions: Record<string, Session[]>) {
  const work: Record<string, Session[]> = {};
  const rooms: Record<string, Session> = {};
  for (const [project, list] of Object.entries(sessions)) {
    work[project] = list.filter((s) => !s.room);
    const room = list.find((s) => s.room);
    if (room) rooms[project] = room;
  }
  return { work, rooms };
}

/** Un chemin de dossier personnel écrit avec `~` : `~/Willy/Sessions/…`. */
export const homePath = (path: string) => path.replace(/^\/(Users|home)\/[^/]+/, "~");

/** Les sessions sans dossier, une par projet caché, la plus récente en tête. */
export function looseSessions(loose: Project[], sessions: Record<string, Session[]>) {
  return loose.flatMap((p) => sessions[p.id] ?? []).sort((a, b) => b.updated_at - a.updated_at);
}

/**
 * Où une nouvelle session commence (⌘N) : dans le dossier choisi, sinon celui de la session ouverte,
 * sinon le premier. Null : sans dossier, quand il n'y en a aucun ou que la session ouverte n'en a pas.
 */
export function newSessionPlace(projects: Project[], folder: string | null, active: Session | null): string | null {
  const known = (id: string | null | undefined) => (projects.some((p) => p.id === id) ? id! : null);
  const inLoose = !!active && active.project_id !== ASSISTANT_PROJECT && !known(active.project_id);
  return known(folder) ?? known(active?.project_id) ?? (inLoose ? null : (projects[0]?.id ?? null));
}

/**
 * Les `max` sessions les plus récentes, et toutes celles que `keep` retient (ouverte, au travail…), la plus
 * récente en tête. `hidden` : combien restent de côté.
 */
export function shortList(list: Session[], max: number, keep: (s: Session) => boolean) {
  const sorted = [...list].sort((a, b) => b.updated_at - a.updated_at);
  const shown = sorted.filter((s, i) => i < max || keep(s));
  return { shown, hidden: sorted.length - shown.length };
}

/** Titre d'une session, pour les notifications. */
export function sessionTitle(sessions: Record<string, Session[]>, sessionId: string) {
  return findSession(sessions, sessionId)?.title ?? "Willy";
}

/**
 * De qui vient une annonce, pour les notifications : ce bot, sinon qui mène la session (son bot, ou
 * l'agent de son terminal). Dans l'Assistant, c'est Willy.
 */
export function speakerName(sessions: Record<string, Session[]>, bots: Bot[], agents: AgentInfo[], sessionId: string, bot?: string) {
  const s = findSession(sessions, sessionId);
  if (!s || s.project_id === ASSISTANT_PROJECT) return "Willy";
  return bot ? botOf(bots, bot).name : leadName(s, bots, agents);
}

const LIST = new Intl.ListFormat("fr");
/** « Léza, Pélikan et Zabrico ». */
export const listOf = (names: string[]) => LIST.format(names);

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

/** Badge du Dock : sessions qui attendent ton accord, plus celles qui ont fini sans être vues. */
export function badgeCount(waiting: Set<string>, unread: Set<string>) {
  return waiting.size + [...unread].filter((id) => !waiting.has(id)).length;
}
