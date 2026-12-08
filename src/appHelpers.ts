// Petites fonctions et constantes de l'écran principal.
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import type { FileChange, PermissionMode, Session } from "./api";
import { hasPendingPermission, type Block, type SessionView } from "./blocks";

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

/** Ajoute un message à celui déjà en file : textes à la suite, pièces jointes sans doublon. */
export function queueDraft(cur: Draft | undefined, text: string, attachments: string[]): Draft {
  return cur
    ? { text: `${cur.text}\n\n${text}`, attachments: [...new Set([...cur.attachments, ...attachments])] }
    : { text, attachments };
}

/** Titre d'une session, pour les notifications. */
export function sessionTitle(sessions: Record<string, Session[]>, sessionId: string) {
  return (
    Object.values(sessions)
      .flat()
      .find((s) => s.id === sessionId)?.title ?? "Willy"
  );
}

/** Projets dont la liste contient la session. */
export function projectsOf(sessions: Record<string, Session[]>, sessionId: string): string[] {
  return Object.entries(sessions)
    .filter(([, list]) => list.some((s) => s.id === sessionId))
    .map(([pid]) => pid);
}

/**
 * Fichier cité par un outil, relatif à `base` (dossier de la session) ou absolu : son chemin
 * relatif s'il fait partie des modifications (pour montrer son diff), sinon le chemin à montrer
 * dans le Finder.
 */
export function locateFile(
  path: string,
  base: string,
  changed: FileChange[] | undefined,
): { diff: string } | { reveal: string } {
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
  return { reveal: win ? shown.replace(/\//g, "\\") : shown };
}

/** Sessions qui travaillent, et celles qui attendent ton accord. */
export function sessionStatus(views: Map<string, SessionView>) {
  const running = new Set<string>();
  const waiting = new Set<string>();
  for (const [id, v] of views) {
    if (v.running) running.add(id);
    if (hasPendingPermission(v.blocks)) waiting.add(id);
  }
  return { running, waiting };
}

/** Badge du Dock : sessions qui attendent ton accord, plus celles qui ont fini sans être vues. */
export function badgeCount(waiting: Set<string>, unread: Set<string>) {
  return waiting.size + [...unread].filter((id) => !waiting.has(id)).length;
}
