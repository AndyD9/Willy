// Logique pure des réglages : rôles, serveur de chaque rôle, alertes, retrait d'un serveur.
import type { Bot, BotEngine, ExternalAgent, Provider, Role, RoleName, Server, ServerInfo, Settings } from "../../api";
import { activeBots, isHome } from "../../bots";
import { fold } from "../../mentions";

export const ROLES: { name: RoleName; label: string; hint: string; empty: string | null }[] = [
  { name: "main", label: "Agent principal", hint: "Te répond et pilote le travail.", empty: null },
  { name: "subagent", label: "Sous-agents", hint: "Recherches et tâches déléguées.", empty: "Comme l'agent principal" },
  { name: "summary", label: "Résumés", hint: "Un petit modèle rapide suffit.", empty: "Comme l'agent principal" },
  { name: "title", label: "Titres des sessions", hint: "Sinon, ton premier message.", empty: "Aucun" },
  { name: "embed", label: "Recherche par le sens", hint: "Pour chercher dans les documents.", empty: "Désactivée" },
];

/** Rôles qui font tourner un agent ou un résumé : ceux dont le contexte compte. */
const AGENT_ROLES = ["main", "subagent", "summary"] as const;

/** Résultat du test de connexion d'un serveur. */
export interface Probe {
  loading: boolean;
  error: string | null;
  models: string[];
  info: ServerInfo | null;
}

/** Serveur de l'agent principal : celui choisi, sinon le premier. */
export function mainServerId(s: Settings) {
  return s.roles.main.server || s.servers[0]?.id;
}

/** Serveur d'un rôle (vide = celui de l'agent principal). */
export function roleServer(s: Settings, r: RoleName) {
  const mainId = mainServerId(s);
  return s.servers.find((x) => x.id === (s.roles[r].server || mainId)) ?? s.servers[0];
}

/** Modèle dont le contexte fait foi pour un serveur : celui de son premier rôle, l'agent principal d'abord. */
export function modelOn(s: Settings, serverId: string): string | undefined {
  for (const r of AGENT_ROLES) {
    // Un rôle sans modèle reprend l'agent principal, serveur compris.
    const own = r === "main" || s.roles[r].model !== "";
    const target = own ? roleServer(s, r) : roleServer(s, "main");
    const model = own ? s.roles[r].model : s.roles.main.model;
    if (target.id === serverId && model) return model;
  }
  return undefined;
}

/**
 * Contexte à retenir d'après ce que le serveur annonce ; `current` s'il n'annonce rien. La limite d'un modèle
 * n'y entre pas : elle vaut pour ceux qui l'emploient, et le cœur s'en charge (llm/server.rs, `sync_servers`).
 */
export const detectedContext = (info: ServerInfo, current: number) => info.context_window || current;

/** D'où vient un serveur : un logiciel chez soi, ou un fournisseur en ligne. */
export interface Software {
  label: string;
  provider: Provider;
  /** Son adresse par défaut ; "" garde celle qui est saisie. */
  url: string;
  /** Fournisseur en ligne : la page où créer sa clé. */
  keys?: string;
}

const OTHER = "Autre";

export const SOFTWARE: Software[] = [
  { label: "Ollama", provider: "ollama", url: "http://localhost:11434" },
  { label: "LM Studio", provider: "openai", url: "http://localhost:1234/v1" },
  { label: "llama.cpp", provider: "openai", url: "http://localhost:8080/v1" },
  { label: "vLLM", provider: "openai", url: "http://localhost:8000/v1" },
  { label: "Venice", provider: "openai", url: "https://api.venice.ai/api/v1", keys: "https://venice.ai/settings/api" },
  { label: "OpenRouter", provider: "openai", url: "https://openrouter.ai/api/v1", keys: "https://openrouter.ai/settings/keys" },
  { label: "Refuseless", provider: "openai", url: "https://api.refuseless.com/v1", keys: "https://refuseless.com" },
  { label: OTHER, provider: "openai", url: "" },
];

/** Requêtes qu'on s'autorise en même temps chez un fournisseur en ligne : il n'en annonce pas le nombre. */
const ONLINE_SLOTS = 4;

function originOf(url: string) {
  try {
    return new URL(url).origin;
  } catch {
    return null;
  }
}

/** Les deux adresses mènent-elles à la même machine ? Une clé enregistrée ne sert que là (voir store/keys.rs). */
export function sameOrigin(a: string, b: string) {
  return originOf(a) !== null && originOf(a) === originOf(b);
}

/** Port d'une adresse ("" si elle n'en a pas, ou n'est pas encore une adresse). */
function portOf(url: string) {
  return /^https?:\/\/[^/]*:(\d+)/.exec(url)?.[1] ?? "";
}

/** Le fournisseur en ligne à cette adresse, s'il est de ceux que Willy connaît. */
export function onlineOf(server: Pick<Server, "base_url">): Software | undefined {
  return SOFTWARE.find((x) => x.keys && sameOrigin(x.url, server.base_url));
}

/** Logiciel deviné d'après l'adresse et le protocole : rien d'autre ne le dit dans les réglages. */
export function softwareOf(server: Pick<Server, "provider" | "base_url">): string {
  if (server.provider === "ollama") return "Ollama";
  const port = portOf(server.base_url);
  return onlineOf(server)?.label ?? SOFTWARE.find((x) => x.provider === "openai" && port && portOf(x.url) === port)?.label ?? OTHER;
}

/** Ce que ce choix change dans un serveur ; son nom aussi, si ce n'est pas l'utilisateur qui l'a donné. */
export function withSoftware(server: Server, label: string): Server {
  const picked = SOFTWARE.find((x) => x.label === label)!;
  const named = server.name.trim() !== "" && !/^Serveur \d+$/.test(server.name) && !SOFTWARE.some((x) => x.label === server.name);
  return {
    ...server,
    name: named || label === OTHER ? server.name : label,
    provider: picked.provider,
    base_url: picked.url || server.base_url,
    slots: picked.keys ? ONLINE_SLOTS : server.slots,
  };
}

/** Ce qui manque à ce serveur pour répondre, ou ce qu'il risque ; null si tout va bien. `hasKey` : saisie ou enregistrée. */
export function keyWarning(server: Pick<Server, "base_url">, hasKey: boolean): string | null {
  const online = onlineOf(server);
  if (online && !hasKey) return `${online.label} montre ses modèles à tout le monde, mais ne répond qu'avec une clé.`;
  if (hasKey && /^http:/.test(server.base_url) && !isHome(server)) return "Cette adresse n'est pas chiffrée (http) : ta clé et tes conversations y passeraient en clair.";
  return null;
}

/** « 1,75 $ lus, 5,50 $ écrits par million de tokens » ; un modèle gratuit se dit aussi. */
export function priceText({ input, output }: NonNullable<ServerInfo["price"]>): string {
  if (!input && !output) return "gratuit";
  const dollars = (n: number) => `${n.toLocaleString("fr-FR", { minimumFractionDigits: 2, maximumFractionDigits: n < 0.1 ? 3 : 2 })} $`;
  return `${dollars(input)} lus, ${dollars(output)} écrits par million de tokens`;
}

/** Le serveur et le modèle d'un rôle, en une seule valeur de menu ("" = pas de modèle à lui). */
export function roleChoice(s: Settings, r: RoleName): string {
  return s.roles[r].model && choiceValue(roleServer(s, r).id, s.roles[r].model);
}

/** Le modèle propre à un bot, de même ("" = celui de l'agent principal). */
export function botChoice(s: Settings, engine: Extract<BotEngine, { kind: "model" }>): string {
  return engine.model && choiceValue(engine.server || (mainServerId(s) ?? ""), engine.model);
}

/** Un bot par un modèle, celui de l'agent principal tant qu'on ne lui en choisit pas un. */
export const modelEngine = (): BotEngine => ({ kind: "model", server: "", model: "", thinking: "", temperature: null, max_tokens: null, images: "" });

/** Les couleurs de bot, par leur nom dans index.css (`data-tint`). */
export const COLORS = [
  { value: "yellow", label: "Jaune" },
  { value: "coral", label: "Corail" },
  { value: "blue", label: "Bleu" },
  { value: "green", label: "Vert" },
  { value: "gray", label: "Gris" },
];

/** Un bot à remplir : un nom encore libre, une couleur que personne n'a, le modèle de l'agent principal. */
export function newBot(bots: Bot[], id: string): Bot {
  const taken = new Set(bots.filter((b) => !b.retired).map((b) => fold(b.name)));
  let name = "Nouveau bot";
  for (let n = 2; taken.has(fold(name)); n++) name = `Nouveau bot ${n}`;
  const color = COLORS.find((c) => !bots.some((b) => !b.retired && b.color === c.value))?.value ?? "gray";
  return { id, name, color, icon: "bot", card: "", engine: modelEngine(), retired: false };
}

export function choiceValue(serverId: string, model: string) {
  return JSON.stringify([serverId, model]);
}

/** L'inverse : ce que le menu change dans le rôle. Sans modèle, le rôle suit l'agent principal. */
export function fromChoice(value: string): Partial<Role> & Pick<Role, "server" | "model"> {
  const [server, model] = value ? (JSON.parse(value) as [string, string]) : ["", ""];
  // Ce que Willy savait de l'ancien modèle ne dit rien du nouveau.
  return { server, model, context_window: null, vision: null, tools: null, max_output: null };
}

/** Deux modèles différents sur le même serveur : llama.cpp n'en charge qu'un, Ollama recharge. */
export function modelWarnings(s: Settings, probes: Record<string, Probe>): string[] {
  const warnings: string[] = [];
  for (const server of s.servers) {
    const roles = ROLES.filter((r) => r.name !== "embed" && roleServer(s, r.name).id === server.id).map(
      (r) => s.roles[r.name].model || (r.name === "title" ? "" : s.roles.main.model),
    );
    // Un bot sans modèle à lui prend celui de l'agent principal, déjà compté.
    const bots = activeBots(s).map(({ engine }) =>
      engine.kind === "model" && (engine.server || roleServer(s, "main").id) === server.id ? engine.model : "",
    );
    const used = new Set([...roles, ...bots].filter(Boolean));
    if (used.size < 2) continue;
    const kind = probes[server.id]?.info?.kind;
    if (kind === "llama.cpp" && (probes[server.id]?.models.length ?? 0) < 2)
      warnings.push(`${server.name} (llama.cpp) ne sert qu'un modèle : les rôles et les bots qui en demandent un autre recevront quand même celui-là.`);
    else if (server.provider === "ollama")
      warnings.push(`${server.name} (Ollama) devra garder ${used.size} modèles en mémoire, ou les recharger à chaque changement de rôle ou de bot.`);
  }
  return warnings;
}

/** Retire un serveur ; les rôles qui l'utilisaient reviennent au serveur principal (ou au premier pour l'agent principal). */
export function withoutServer(cur: Settings, id: string): Settings {
  const servers = cur.servers.filter((x) => x.id !== id);
  const roles = { ...cur.roles };
  for (const r of Object.keys(roles) as RoleName[]) {
    if (roles[r].server === id) roles[r] = { ...roles[r], server: r === "main" ? servers[0].id : "" };
  }
  // Un bot garde son modèle, demandé au serveur principal.
  const bots = cur.bots.map((b) => (b.engine.kind === "model" && b.engine.server === id ? { ...b, engine: { ...b.engine, server: "" } } : b));
  return { ...cur, servers, roles, bots };
}

/** Préfixe de l'id d'un agent CLI ajouté à la main (les préréglages ont l'id de leur programme). */
const CUSTOM_AGENT = "custom-";

export function isCustomAgent(a: ExternalAgent) {
  return a.id.startsWith(CUSTOM_AGENT);
}

/** Un agent CLI vide, à remplir, avec un id qui n'est pas dans `taken`. */
export function customAgent(taken: string[]): ExternalAgent {
  let n = taken.length + 1;
  while (taken.includes(`${CUSTOM_AGENT}${n}`)) n++;
  return { id: `${CUSTOM_AGENT}${n}`, name: "", command: "", args: [], resume_args: [], keep_api_keys: false, chat: "", chat_args: [] };
}

/** « aider --model sonnet » → programme et arguments (séparés par des espaces, sans guillemets). */
export function parseCommandLine(line: string): { command: string; args: string[] } {
  const [command = "", ...args] = line.trim().split(/\s+/).filter(Boolean);
  return { command, args };
}

export function commandLine(command: string, args: string[]) {
  return [command, ...args].join(" ");
}

/** Nombre saisi, ramené entre `min` et `max` ; undefined si ce n'en est pas un. */
export function numberIn(min: number, max: number) {
  return (text: string) => {
    const n = Number(text.replace(",", "."));
    return text.trim() && Number.isFinite(n) ? Math.min(max, Math.max(min, n)) : undefined;
  };
}
