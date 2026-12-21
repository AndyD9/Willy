// Les bots : des voix nommées, reliées chacune à l'IA que l'utilisateur lui choisit, modèle ou agent CLI
// (voir src-tauri/src/bots.rs). Ici, de quoi les retrouver, savoir lesquels peuvent répondre et ce qui
// sort de chez lui ; leur visage est dans speaker.tsx.
import { serverOf, type AgentInfo, type Bot, type Server, type Session, type Settings, type Spent } from "./api";
import { authorOf, type Block, type UserBlock } from "./blocks";

/** Willy lui-même, par le modèle de l'agent principal : il mène l'Assistant. Il n'est pas dans les réglages. */
const WILLY_BOT: Bot = {
  id: "willy",
  name: "Willy",
  color: "yellow",
  icon: "bot",
  card: "",
  engine: { kind: "model", server: "", model: "", thinking: "", temperature: null, max_tokens: null, images: "" },
  retired: false,
};

/** Qui mène une session : un bot, ou un agent CLI qui n'a que son terminal. */
export type Lead = { bot: string } | { agent: string };

/** Un bot des réglages ; s'il en a disparu, son id en tient lieu de nom. */
export function botOf(bots: Bot[], id: string): Bot {
  const unknown: Bot = { id, name: id, color: "gray", icon: "bot", card: "", engine: { kind: "cli", agent: "", model: "" }, retired: true };
  return bots.find((b) => b.id === id) ?? (id === WILLY_BOT.id ? WILLY_BOT : unknown);
}

/**
 * Le bot tel qu'une session le voit : avec le modèle qu'elle lui a choisi, à la place de celui de ses
 * réglages (comme `Settings::in_session`, src-tauri/src/bots.rs).
 */
export function inSession(bot: Bot, session: Session, settings: Settings | null): Bot {
  const chosen = session.models[bot.id];
  const { engine } = bot;
  if (!chosen) return bot;
  if (engine.kind === "cli") return { ...bot, engine: { ...engine, model: chosen.model } };
  if (engine.server === chosen.server && engine.model === chosen.model) return bot;
  // Ses réglages de réflexion restent, ceux de l'agent principal s'il le suivait ; ce qui a été lu de l'ancien modèle, non.
  const base = engine.model || !settings ? engine : { ...settings.roles.main, kind: "model" as const };
  const fresh = { context_window: null, vision: null, tools: null, max_output: null };
  return { ...bot, engine: { ...base, ...fresh, server: chosen.server, model: chosen.model } };
}

/** Les bots qu'on n'a pas retirés. */
export const activeBots = (settings: Settings | null) => (settings?.bots ?? []).filter((b) => !b.retired);

/** Celui qui mène une nouvelle session : celui des réglages, sinon le premier encore là. */
export function defaultBot(settings: Settings | null): Bot {
  const bots = activeBots(settings);
  return bots.find((b) => b.id === settings?.default_bot) ?? bots[0] ?? WILLY_BOT;
}

/** L'agent CLI qui le fait parler : sa conversation se tient chez lui, hors de la machine. */
export const cliOf = (bot: Bot) => (bot.engine.kind === "cli" ? bot.engine.agent : null);

/** L'IA d'un bot, telle qu'on la nomme : son modèle, ou son agent CLI. */
export function aiOf(bot: Bot, settings: Settings | null, agents: AgentInfo[]) {
  if (bot.engine.kind === "cli") return agentName(agents, bot.engine.agent);
  return bot.engine.model || settings?.roles.main.model || "";
}

/** Le serveur du modèle d'un bot : le sien, sinon celui de l'agent principal. Null s'il passe par un agent CLI. */
export function serverOfBot({ engine }: Bot, settings: Settings | null): Server | null {
  if (engine.kind === "cli" || !settings) return null;
  const own = engine.model ? settings.servers.find((s) => s.id === engine.server) : undefined;
  return own ?? serverOf(settings, "main");
}

/** Ce serveur est-il chez l'utilisateur (sa machine, son réseau) ? Une adresse publique part en ligne. */
export function isHome(server: Pick<Server, "base_url">): boolean {
  let host: string;
  try {
    host = new URL(server.base_url).hostname.replace(/^\[|\]$/g, "");
  } catch {
    return false;
  }
  if (host.includes(":")) return host === "::1" || /^f[cd]|^fe80/.test(host);
  const [a, b] = host.split(".").map(Number);
  // 100.64/10 : les adresses d'un réseau privé virtuel (Tailscale).
  const reserved = a === 127 || a === 10 || (a === 192 && b === 168) || (a === 172 && b >= 16 && b < 32) || (a === 100 && b >= 64 && b < 128);
  return /^[\d.]+$/.test(host) ? reserved || host === "0.0.0.0" : !host.includes(".") || /\.(local|lan|home|internal|localhost|ts\.net)$/.test(host);
}

/** Ce qu'il lit sort-il de chez l'utilisateur ? */
export function goesOut(bot: Bot, settings: Settings | null) {
  const server = serverOfBot(bot, settings);
  return server ? !isHome(server) : cliOf(bot) !== null;
}

const SUBSCRIPTION = "ton abonnement";

/** Par où passe un bot, en deux mots : c'est ce qui dit où partent les conversations, et qui paie. */
export function whereOf(bot: Bot, settings: Settings | null) {
  if (cliOf(bot) !== null) return SUBSCRIPTION;
  const server = serverOfBot(bot, settings);
  if (!server || isHome(server)) return "chez toi";
  // Avec une clé, c'est elle que le fournisseur facture.
  return server.key ? `${server.name}, payé à l'usage` : `en ligne, ${server.name}`;
}

/** Son modèle ne sait pas appeler d'outils : il discute, sans lire ni modifier de fichiers. */
export function onlyTalks({ engine }: Bot, settings: Settings | null) {
  if (engine.kind === "cli") return false;
  return (engine.model ? engine : settings?.roles.main)?.tools === false;
}

/** Ce que les fournisseurs en ligne ont lu et écrit dans une session : un modèle chez soi ne coûte rien. */
export function paidUse(spent: Spent[], settings: Settings | null) {
  return spent.filter((x) => {
    const server = settings?.servers.find((s) => s.id === x.server);
    return !server || !isHome(server);
  });
}

/** Les bots qui peuvent répondre maintenant. */
export const readyBots = (settings: Settings | null, agents: AgentInfo[]) => activeBots(settings).filter((b) => whyMissing(b, settings, agents) === null);

/** Pourquoi ce bot ne peut pas répondre ; null s'il le peut. */
export function whyMissing(bot: Bot, settings: Settings | null, agents: AgentInfo[]): string | null {
  const cli = cliOf(bot);
  if (cli === null) return aiOf(bot, settings, agents) ? null : "Aucun modèle choisi dans les réglages";
  const agent = agents.find((a) => a.id === cli);
  if (!agent?.found) return `${agentName(agents, cli)} n'est pas installé`;
  return agent.chat ? null : `${agent.name} ne répond pas encore dans le fil`;
}

/** Les agents CLI installés qui n'ont que leur terminal : aucun bot ne parle par eux. */
export const terminalAgents = (agents: AgentInfo[]) => agents.filter((a) => a.found && !a.chat);

/** Un choix de « qui mène la nouvelle session » ; sans visage pour un agent en terminal. */
export interface LeadChoice {
  name: string;
  face: Bot | null;
  /** Par où il passe (voir `whereOf`). */
  where: string;
  lead: Lead;
}

/** Qui peut mener une nouvelle session, à part le bot par défaut. */
export function leadChoices(settings: Settings | null, agents: AgentInfo[]): LeadChoice[] {
  const usual = defaultBot(settings).id;
  return [
    ...readyBots(settings, agents).filter((b) => b.id !== usual).map((b) => ({ name: b.name, face: b, where: whereOf(b, settings), lead: { bot: b.id } })),
    ...terminalAgents(agents).map((a) => ({ name: a.name, face: null, where: SUBSCRIPTION, lead: { agent: a.id } })),
  ];
}

/** Nom affiché d'un agent CLI (son id s'il a disparu des réglages). */
export function agentName(agents: AgentInfo[], id: string) {
  return agents.find((a) => a.id === id)?.name ?? id;
}

/** Nom de qui mène cette session. */
export function leadName(s: Session, bots: Bot[], agents: AgentInfo[]) {
  return s.agent ? agentName(agents, s.agent) : botOf(bots, s.lead ?? "").name;
}

/** Le bot qui a donné la dernière réponse du fil (null : personne encore). */
export function lastAuthor(blocks: Block[]) {
  return [...blocks].reverse().map(authorOf).find((bot) => bot !== null) ?? null;
}

/**
 * Peut-on reprendre la conversation à ce message ? Non si un des bots présents qui gardent leur propre
 * conversation (agent CLI) a parlé depuis : Willy ne peut pas la raccourcir.
 */
export function canRewind(blocks: Block[], message: UserBlock, members: Bot[]) {
  const keepers = new Set(members.filter((b) => cliOf(b) !== null).map((b) => b.id));
  return blocks.slice(blocks.indexOf(message) + 1).every((b) => !keepers.has(authorOf(b) ?? ""));
}

/**
 * Confier la conversation à ce bot en envoie-t-il une partie hors de la machine, qu'il n'a pas vue ?
 * Oui dès que son IA est en ligne et qu'elle a avancé sans lui : c'est à confirmer avant.
 */
export function sharesHistory(blocks: Block[], bot: Bot, settings: Settings | null) {
  return goesOut(bot, settings) && blocks.length > 0 && lastAuthor(blocks) !== bot.id;
}
