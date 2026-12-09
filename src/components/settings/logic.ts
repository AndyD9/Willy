// Logique pure des réglages : rôles, serveur de chaque rôle, alertes, retrait d'un serveur.
import type { ExternalAgent, RoleName, ServerInfo, Settings } from "../../api";

export const ROLES: { name: RoleName; label: string; hint: string; empty: string | null }[] = [
  { name: "main", label: "Agent principal", hint: "Converse avec toi et pilote le travail.", empty: null },
  { name: "subagent", label: "Sous-agents", hint: "Recherches et sous-tâches déléguées.", empty: "Même modèle que l'agent principal" },
  {
    name: "summary",
    label: "Résumés du contexte",
    hint: "Un petit modèle rapide suffit. Réflexion coupée par défaut.",
    empty: "Même modèle que l'agent principal",
  },
  {
    name: "title",
    label: "Titres des sessions",
    hint: "Facultatif. Sans modèle, le titre reprend ton premier message.",
    empty: "Désactivé",
  },
  {
    name: "embed",
    label: "Embeddings",
    hint: "Facultatif. Pour chercher dans les documents par le sens et pas seulement par mots.",
    empty: "Désactivé",
  },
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

/** Contexte à retenir d'après ce que le serveur annonce ; `current` s'il n'annonce rien. */
export function detectedContext(info: ServerInfo, current: number): number {
  const window = info.context_window || current;
  return info.max_context ? Math.min(window, info.max_context) : window;
}

/**
 * Reprend de `live` ce que Willy a lu sur les serveurs avant un tour (contexte, slots, contexte
 * par rôle), sans toucher aux réglages en cours de modification.
 */
export function takeDetected(cur: Settings, live: Settings): Settings {
  const servers = cur.servers.map((x) => {
    const from = live.servers.find((l) => l.id === x.id);
    return from ? { ...x, context_window: from.context_window, slots: from.slots } : x;
  });
  const roles = { ...cur.roles };
  for (const r of AGENT_ROLES) {
    roles[r] = { ...roles[r], context_window: live.roles[r].context_window ?? null };
  }
  return { ...cur, servers, roles };
}

/** Deux modèles différents sur le même serveur : llama.cpp n'en charge qu'un, Ollama recharge. */
export function modelWarnings(s: Settings, probes: Record<string, Probe>): string[] {
  const warnings: string[] = [];
  for (const server of s.servers) {
    const used = new Set(
      ROLES.filter((r) => r.name !== "embed" && roleServer(s, r.name).id === server.id)
        .map((r) => s.roles[r.name].model || (r.name === "title" ? "" : s.roles.main.model))
        .filter(Boolean),
    );
    if (used.size < 2) continue;
    const kind = probes[server.id]?.info?.kind;
    if (kind === "llama.cpp" && (probes[server.id]?.models.length ?? 0) < 2)
      warnings.push(`${server.name} (llama.cpp) ne sert qu'un modèle : les rôles qui en demandent un autre recevront quand même celui-là.`);
    else if (server.provider === "ollama")
      warnings.push(`${server.name} (Ollama) devra garder ${used.size} modèles en mémoire, ou les recharger à chaque changement de rôle.`);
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
  return { ...cur, servers, roles };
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

/** À l'enregistrement : un agent sans commande ne peut rien lancer ; sans nom, il prend celui de sa commande. */
export function withoutEmptyAgents(s: Settings): Settings {
  const agents = s.agents
    .filter((a) => a.command.trim())
    .map((a) => (a.name.trim() ? a : { ...a, name: a.command }));
  return { ...s, agents };
}
