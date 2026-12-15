// Identité de l'app côté interface : la même que src-tauri/src/app_id.rs (un test Rust vérifie
// qu'elles restent égales). Un fork de Willy change ce fichier, app_id.rs et tauri.conf.json.
//
// Le nom de l'agent dans le fil (« Willy », speaker.tsx) n'en fait pas partie : c'est le
// personnage, pas l'app.

/** Nom de l'app, en tête de la barre latérale et de l'accueil. */
export const APP_NAME = "Willy";

/** Dossier de l'app dans le dossier personnel, tel qu'on l'affiche. */
export const HOME_DIR = "~/.willy";

/** Port par défaut du serveur MCP de pilotage. */
export const DEFAULT_SUPERVISE_PORT = 47321;

/** Nom du serveur MCP de pilotage chez l'agent CLI (`claude mcp add … willy`). */
export const MCP_NAME = "willy";

/** Nom d'une version dans les nouveautés. */
export function versionLabel(version: string) {
  return `WillyAlpha-${version}`;
}
