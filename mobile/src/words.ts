// Ce que l'app dit à partir de ce que le Mac raconte : sans état, sans écran.
import type { Session } from "../../src/api";
import type { Objective } from "../../src/components/objectives/objectivesApi";
import { splitBrief } from "../../src/components/transcript/steps";
import { parseArgs, TOOL_LABELS, toolSummary } from "../../src/components/transcript/tools";
import type { Refusal, Status } from "./phone";

/** Réponse à `recent` (remote/src/protocol.rs). */
export interface Recent {
  session: Session;
  project: string;
  running: boolean;
  doing: { tool: string; arguments: string } | null;
  outcome: "done" | "failed" | "stopped" | null;
  error: string | null;
  /** La dernière réponse, si rien n'a été écrit après elle. */
  said: string | null;
}

/** Une demande d'accord en attente. */
export interface Ask {
  session: string;
  id: string;
  tool: string;
  title: string;
  detail: string;
  /** La modification d'un fichier ordinaire du projet : c'est le Mac qui le dit. */
  ordinary?: boolean;
}

/** Un texte Markdown en clair, sur une ligne. */
export function plain(text: string) {
  return text
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/[#*`>|]|__/g, "")
    .replace(/\s+/g, " ")
    .trim();
}

/** La première phrase, ou le premier titre. */
function firstSentence(text: string) {
  const line = plain(text.trim().split("\n").find((l) => plain(l)) ?? "");
  return /^.+?[.!?…](?=\s|$)/.exec(line)?.[0] ?? line;
}

/** Ce que fait un outil, en une ligne : « Commande : pnpm test ». */
export function doingLine(tool: string, args: string) {
  const summary = toolSummary(tool, parseArgs(args));
  const label = TOOL_LABELS[tool] ?? tool.replace(/^mcp__/, "").replace(/_+/g, " ");
  return summary ? `${label} : ${summary}` : label;
}

/** Ce que dit l'accueil d'une conversation : ce qu'elle fait, ou comment elle s'est finie. */
export function recentLine(r: Recent) {
  if (r.running) return r.doing ? doingLine(r.doing.tool, r.doing.arguments) : "Réfléchit";
  if (r.outcome === "stopped") return "Arrêté, travail gardé";
  if (r.outcome === "failed") return firstSentence(r.error ?? "") || "Échec";
  if (!r.said) return "Pas de réponse";
  return plain(splitBrief(r.said)?.title ?? firstSentence(r.said));
}

/** La question par laquelle une réponse se termine, s'il y en a une. */
export function question(said: string | null) {
  const last = plain(said?.trim().split(/\n\s*\n/).at(-1) ?? "");
  // Après elle, une phrase courte au plus : « Je le contacte ? Je ne le fais pas sans ton accord. »
  return /(?:^|[.!?…]\s)([^.!?…]*(?:\.\d[^.!?…]*)*\?)(?:\s[^?]{0,120})?$/.exec(last)?.[1].trim() ?? null;
}

export interface Waiting {
  session: string;
  /** Une demande d'accord, ou la question d'un objectif. */
  ask: Ask | null;
  question: string | null;
}

/** Les trois listes de l'accueil. Une conversation n'est que dans la première qui la concerne. */
export function home(recents: Recent[], asks: Ask[], objectives: Objective[], since: number) {
  const waiting: Waiting[] = asks.map((ask) => ({ session: ask.session, ask, question: null }));
  const open = new Set(objectives.filter((o) => o.state !== "done").map((o) => o.session_id));
  for (const r of recents) {
    const asked = open.has(r.session.id) && !r.running ? question(r.said) : null;
    if (asked && !asks.some((a) => a.session === r.session.id)) waiting.push({ session: r.session.id, ask: null, question: asked });
  }
  const rest = recents.filter((r) => !waiting.some((w) => w.session === r.session.id));
  return {
    waiting,
    running: rest.filter((r) => r.running),
    // Une conversation créée sans qu'un tour y ait commencé n'a rien fini.
    done: rest.filter((r) => !r.running && r.session.updated_at > since && (r.outcome || r.said)),
  };
}

export function headline(waiting: number) {
  if (waiting === 0) return "Rien ne t'attend";
  return waiting === 1 ? "1 réponse à donner" : `${waiting} réponses à donner`;
}

/** Un titre comme « Modifier src/a.ts » se met en phrase ; un nom d'outil, non. */
const ACTION = /^\p{Lu}\p{Ll}+(?:er|ir|re)\s/u;
const lower = (s: string) => s.charAt(0).toLowerCase() + s.slice(1);

/** Ce que demande Willy, sur l'accueil (`short`) et dans la conversation (`full`). */
export function askWords(ask: Ask) {
  if (ask.tool === "bash") return { short: "Veut lancer une commande", full: "Lancer cette commande ?" };
  if (ACTION.test(ask.title)) return { short: `Veut ${lower(ask.title)}`, full: `${ask.title} ?` };
  const what = doingLine(ask.title, "");
  return { short: `Veut se servir de « ${what} »`, full: `Accepter « ${what} » ?` };
}

/**
 * Faut-il vérifier qui tient le téléphone ? Oui, sauf pour la modification d'un fichier ordinaire du
 * projet, qui se relit et s'annule. Ici pour l'icône du bouton : la partie Rust décide (line.rs).
 */
export const needsFace = (ask: Ask) => !ask.ordinary;

/** Ce que dit Face ID : le début de ce qui sera autorisé, pour ne pas confondre deux demandes. */
export function faceReason(ask: Ask, mac: string) {
  const [first, ...rest] = (ask.tool === "bash" ? ask.detail : ask.title).trim().split("\n");
  const start = first.length > 60 || rest.length > 0 ? `${first.slice(0, 60).trimEnd()}…` : first;
  return ask.tool === "bash" ? `Pour lancer « ${start} » sur ${mac}` : `Pour autoriser « ${start} » sur ${mac}`;
}

/** La demande tient-elle en entier sur l'accueil ? Sinon, elle s'y lit avant d'y répondre. */
export function fitsHome(detail: string) {
  return detail.length <= 220 && detail.trimEnd().split("\n").length <= 5;
}

/** Pourquoi le Mac a coupé, et quoi faire. */
export function refusalText(why: Refusal | null) {
  switch (why) {
    case "unknown":
    case "removed":
      return "Ton Mac ne connaît plus ce téléphone. Relie-le de nouveau avec le QR code.";
    case "bad_code":
      return "Ce code n'est plus bon. Affiche-en un nouveau sur le Mac.";
    case "declined":
      return "La demande a été refusée sur le Mac, ou y est restée sans réponse.";
    case "phone_too_old":
      return "Cette app est trop ancienne pour ton Mac : mets-la à jour.";
    case "mac_too_old":
      return "Willy est trop ancien sur ton Mac : mets-le à jour.";
    case "replaced":
      return "Ce téléphone est relié à ton Mac par une autre fenêtre de l'app.";
    default:
      return "Ton Mac a coupé la liaison.";
  }
}

const clock = (ms: number) => new Date(ms).toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit" });

/** L'état du Mac, sous son nom. `seen` : dernière fois qu'il a répondu. */
export function macLine(status: Status, ready: boolean | null, seen: number | null) {
  if (status.state === "refused") return "Liaison refusée";
  if (status.state === "away") return seen ? `Injoignable depuis ${clock(seen)}` : "Injoignable";
  if (status.state !== "linked") return "Connexion…";
  if (ready === null) return "Joignable";
  return ready ? "Joignable, modèle prêt" : "Joignable, modèle éteint";
}
export { clock };

/** Ce que fera une session neuve, selon le mode réglé sur le Mac. */
export function modeText(mode: string | undefined) {
  if (mode === "auto") return "Willy modifie les fichiers seul et te demande avant chaque commande.";
  if (mode === "full") return "Willy agit sans te demander.";
  if (mode === "manual") return "Willy te demande avant chaque modification et chaque commande.";
  return null;
}
