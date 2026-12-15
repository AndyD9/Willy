//! Identité de l'app : ce qui la distingue d'une autre app de la famille installée à côté (un
//! fork de Willy, par exemple). Pour en faire une autre app, on change ce fichier,
//! `src/appId.ts` côté interface et `tauri.conf.json` ; les tests ci-dessous vérifient que les
//! trois disent la même chose.
//!
//! Le nom de l'agent dans le fil (« Willy », `src/speaker.tsx`) n'en fait pas partie : c'est le
//! personnage, pas l'app.

/// Identifiant de l'app, celui de `tauri.conf.json` : il nomme son dossier de données.
pub const ID: &str = "dev.willy.app";

/// Nom de l'app hors de sa fenêtre : services OAuth où elle s'enregistre, pages qu'elle ouvre
/// dans le navigateur.
pub const NAME: &str = "Willy";

/// Dossier de l'app dans le dossier personnel (`~/.willy`).
pub const HOME_DIR: &str = ".willy";

/// Service sous lequel les secrets apparaissent dans le trousseau du système.
pub const KEYCHAIN_SERVICE: &str = "Willy";

/// Port par défaut du serveur MCP de pilotage (`supervise/`).
pub const DEFAULT_SUPERVISE_PORT: u16 = 47321;

/// Port de l'adresse de retour OAuth d'un client enregistré à la main, s'il n'en précise pas :
/// le service n'accepte que l'adresse exacte qu'on lui a déclarée.
pub const DEFAULT_CALLBACK_PORT: u16 = 47323;

/// Nom du serveur MCP de pilotage chez l'agent CLI (`claude mcp add … willy`) : ses outils s'y
/// appellent `mcp__willy__…`.
pub const MCP_NAME: &str = "willy";

/// Noms MCP des autres apps de la famille qui peuvent être installées à côté : l'agent CLI que
/// l'app lance ne les pilote pas non plus. Vide pour Willy ; un fork y met `"willy"`.
pub const SIBLING_MCP_NAMES: &[&str] = &[];

#[cfg(test)]
mod tests {
    use super::*;

    /// Sans fenêtre (`willy run`), l'app doit lire la même base que la fenêtre : même
    /// identifiant que Tauri, et le même nom.
    #[test]
    fn tauri_config_says_the_same() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(conf["identifier"], ID);
        assert_eq!(conf["productName"], NAME);
        assert_eq!(conf["app"]["windows"][0]["title"], NAME);
    }

    /// L'interface a sa copie de ces valeurs (`src/appId.ts`) : elle doit rester égale.
    #[test]
    fn interface_says_the_same() {
        let ts = include_str!("../../src/appId.ts");
        for line in [
            format!("export const APP_NAME = \"{NAME}\";"),
            format!("export const HOME_DIR = \"~/{HOME_DIR}\";"),
            format!("export const DEFAULT_SUPERVISE_PORT = {DEFAULT_SUPERVISE_PORT};"),
            format!("export const MCP_NAME = \"{MCP_NAME}\";"),
        ] {
            assert!(ts.contains(&line), "src/appId.ts devrait contenir : {line}");
        }
    }
}
