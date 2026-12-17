// Les bots : des voix nommées, reliées chacune à une IA (voir src-tauri/src/bots.rs). Ici, de quoi
// les retrouver et savoir lesquels peuvent répondre ; leur visage est dans speaker.tsx.
import type { AgentInfo, Bot, Session, Settings } from "./api";
import { authorOf, type Block } from "./blocks";

/** Le bot du modèle local : il mène une session tant qu'on n'en choisit pas un autre. */
export const LOCAL = "zabrico";

/** Qui mène une session : un bot, ou un agent CLI qui n'a que son terminal. */
export type Lead = { bot: string } | { agent: string };

/** Un bot des réglages ; s'il en a disparu, son id en tient lieu de nom. */
export function botOf(bots: Bot[], id: string): Bot {
  return bots.find((b) => b.id === id) ?? { id, name: id, color: "gray", icon: "bot", card: "", engine: { kind: "cli", agent: "", model: "" } };
}

/** L'agent CLI qui le fait parler : sa conversation se tient chez lui, hors de la machine. */
export const cliOf = (bot: Bot) => (bot.engine.kind === "cli" ? bot.engine.agent : null);

/** L'IA d'un bot, telle qu'on la nomme : son modèle, ou son agent CLI. */
export function aiOf(bot: Bot, settings: Settings | null, agents: AgentInfo[]) {
  if (bot.engine.kind === "cli") return agentName(agents, bot.engine.agent);
  return bot.engine.model || settings?.roles.main.model || "";
}

/** Les bots qui peuvent répondre maintenant : un modèle est choisi, ou leur agent CLI est installé. */
export function readyBots(settings: Settings | null, agents: AgentInfo[]): Bot[] {
  return (settings?.bots ?? []).filter((b) => {
    const cli = cliOf(b);
    return cli === null ? !!aiOf(b, settings, agents) : agents.some((a) => a.id === cli && a.found && a.chat);
  });
}

/** Les agents CLI installés qui n'ont que leur terminal : aucun bot ne parle par eux. */
export const terminalAgents = (agents: AgentInfo[]) => agents.filter((a) => a.found && !a.chat);

/** Un choix de « qui mène la nouvelle session » ; sans visage pour un agent en terminal. */
export interface LeadChoice {
  name: string;
  face: Bot | null;
  lead: Lead;
}

/** Qui peut mener une nouvelle session, à part le bot du modèle local. */
export function leadChoices(settings: Settings | null, agents: AgentInfo[]): LeadChoice[] {
  return [
    ...readyBots(settings, agents).filter((b) => b.id !== LOCAL).map((b) => ({ name: b.name, face: b, lead: { bot: b.id } })),
    ...terminalAgents(agents).map((a) => ({ name: a.name, face: null, lead: { agent: a.id } })),
  ];
}

/** Nom affiché d'un agent CLI (son id s'il a disparu des réglages). */
export function agentName(agents: AgentInfo[], id: string) {
  return agents.find((a) => a.id === id)?.name ?? id;
}

/** Nom de qui mène cette session. */
export function leadName(s: Session, bots: Bot[], agents: AgentInfo[]) {
  return s.agent ? agentName(agents, s.agent) : botOf(bots, s.lead ?? LOCAL).name;
}

/** Le bot qui a donné la dernière réponse du fil (null : personne encore). */
export function lastAuthor(blocks: Block[]) {
  return [...blocks].reverse().map(authorOf).find((bot) => bot !== null) ?? null;
}

/**
 * Confier la conversation à ce bot en envoie-t-il une partie hors de la machine, qu'il n'a pas vue ?
 * Oui dès qu'il parle par un agent CLI et qu'elle a avancé sans lui : c'est à confirmer avant.
 */
export function sharesHistory(blocks: Block[], bot: Bot) {
  return cliOf(bot) !== null && blocks.length > 0 && lastAuthor(blocks) !== bot.id;
}
