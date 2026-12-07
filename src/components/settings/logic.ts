// Logique pure des réglages : rôles, serveur de chaque rôle, alertes, retrait d'un serveur.
import type { RoleName, ServerInfo, Settings } from "../../api";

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
