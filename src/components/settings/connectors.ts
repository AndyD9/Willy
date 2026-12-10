// Connecteurs proposés d'un clic, et lecture du formulaire « Autre ».
import type { McpSecrets, McpServerConfig } from "../../api";
import { parseCommandLine } from "./logic";

export interface CatalogEntry {
  /** Nom du connecteur : celui que portent ses outils (mcp__nom__outil). */
  name: string;
  label: string;
  hint: string;
  server: McpServerConfig;
}

const remote = (url: string): McpServerConfig => ({ type: "http", url });

/** Serveurs MCP officiels. Les distants demandent une connexion dans le navigateur au premier usage. */
export const CATALOG: CatalogEntry[] = [
  {
    name: "figma",
    label: "Figma",
    hint: "Lire les maquettes, les variables et les composants. Connexion à ton compte Figma.",
    server: remote("https://mcp.figma.com/mcp"),
  },
  {
    name: "figma-desktop",
    label: "Figma (app de bureau)",
    hint: "Passe par l'app Figma ouverte sur ce poste, serveur MCP activé en Dev Mode. Sans connexion.",
    server: remote("http://127.0.0.1:3845/mcp"),
  },
  { name: "notion", label: "Notion", hint: "Chercher, lire et écrire des pages.", server: remote("https://mcp.notion.com/mcp") },
  { name: "linear", label: "Linear", hint: "Tickets, projets et cycles.", server: remote("https://mcp.linear.app/mcp") },
  { name: "sentry", label: "Sentry", hint: "Erreurs et incidents de tes projets.", server: remote("https://mcp.sentry.dev/mcp") },
  {
    name: "context7",
    label: "Context7",
    hint: "Documentation à jour des bibliothèques. Sans compte.",
    server: remote("https://mcp.context7.com/mcp"),
  },
  {
    name: "playwright",
    label: "Playwright",
    hint: "Piloter un navigateur. Tourne sur ce poste avec npx (Node.js requis).",
    server: { command: "npx", args: ["-y", "@playwright/mcp@latest"] },
  },
];

export interface CustomForm {
  name: string;
  /** Une adresse http(s) pour un serveur distant, sinon la commande qui lance un serveur local. */
  target: string;
  /** Jeton d'accès, pour un serveur distant qui n'a pas de connexion dans le navigateur. */
  token: string;
  /** Client OAuth créé à la main chez le service, s'il n'enregistre pas ses clients tout seul. */
  clientId: string;
  clientSecret: string;
}


export const isUrl = (target: string) => /^https?:\/\//i.test(target.trim());

/** Le nom se limite à ce qu'un nom d'outil accepte. */
export const validName = (name: string) => /^[A-Za-z0-9_-]+$/.test(name);

/** La configuration à écrire et les secrets à ranger à part, ou ce qui manque au formulaire. */
export function customServer(form: CustomForm): { server: McpServerConfig; secrets: McpSecrets } | { error: string } {
  const target = form.target.trim();
  if (!validName(form.name.trim())) return { error: "Nom : lettres, chiffres, tirets et tirets bas seulement." };
  if (!target) return { error: "Indique l'adresse du serveur, ou la commande qui le lance." };
  if (isUrl(target)) {
    const [token, clientId, clientSecret] = [form.token.trim(), form.clientId.trim(), form.clientSecret.trim()];
    if (token && clientId) return { error: "Un jeton d'accès ou un client OAuth, pas les deux." };
    if (token) return { server: remote(target), secrets: { token } };
    if (clientId) return { server: { type: "http", url: target, oauth: { clientId } }, secrets: clientSecret ? { clientSecret } : {} };
    return { server: remote(target), secrets: {} };
  }
  const { command, args } = parseCommandLine(target);
  return { server: args.length ? { command, args } : { command }, secrets: {} };
}
