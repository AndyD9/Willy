//! Les clés des serveurs de modèles. Elles sont dans le rangement des secrets (`secrets.rs`) : la base
//! n'en garde qu'une référence (`Server::key`), et l'interface ne reçoit que celle-ci.

use super::Store;
use crate::types::{Server, Settings};
use anyhow::Result;
use std::time::{Duration, Instant};

/// Une clé introuvable (trousseau verrouillé, ou accès refusé) n'est pas redemandée avant ce temps : les
/// réglages se relisent à chaque outil, et chaque demande peut ouvrir une fenêtre du système.
const MISSING: Duration = Duration::from_secs(30);

/// Les clés déjà lues, ou cherchées en vain, et quand.
pub(super) type Known = std::collections::HashMap<String, (Option<String>, Instant)>;

/// La même machine au bout de ces deux adresses : une clé saisie pour l'une ne part pas vers une autre.
fn same_host(a: &str, b: &str) -> bool {
    let origin = |url: &str| reqwest::Url::parse(url.trim()).ok().map(|u| u.origin());
    origin(a).is_some_and(|a| Some(a) == origin(b))
}

impl Store {
    /// Remet à chaque serveur la clé que sa référence désigne.
    pub(super) fn fill_keys(&self, settings: &mut Settings) {
        let mut known = self.keys.lock().unwrap();
        for server in settings.servers.iter_mut().filter(|s| !s.key.is_empty() && s.api_key.is_empty()) {
            let fresh = known.get(&server.key).filter(|(value, read)| value.is_some() || read.elapsed() < MISSING).cloned();
            let (value, _) = fresh.unwrap_or_else(|| {
                let found = (crate::secrets::store().get(&server.key), Instant::now());
                known.insert(server.key.clone(), found.clone());
                found
            });
            server.api_key = value.unwrap_or_default();
        }
    }

    /// Range les clés nouvelles et garde les autres. Sans clé saisie, un serveur garde la sienne tant
    /// qu'il reste à la même adresse.
    pub(super) fn keep_keys(&self, before: &Settings, after: &mut Settings) -> Result<()> {
        for server in &mut after.servers {
            let known = before.server(&server.id).filter(|k| !k.key.is_empty());
            let typed = server.api_key.trim();
            server.key = match known {
                Some(k) if typed.is_empty() && k.key == server.key && same_host(&k.base_url, &server.base_url) => k.key.clone(),
                _ if typed.is_empty() => String::new(),
                Some(k) if k.api_key == typed => k.key.clone(),
                _ => {
                    let key = format!("server:{}", uuid::Uuid::new_v4());
                    crate::secrets::store().put(&key, typed)?;
                    self.keys.lock().unwrap().insert(key.clone(), (Some(typed.to_string()), Instant::now()));
                    key
                }
            };
        }
        Ok(())
    }

    /// Retire les clés que plus aucun serveur ne désigne.
    pub(super) fn drop_keys(&self, before: &Settings, after: &Settings) {
        for old in before.servers.iter().filter(|s| !s.key.is_empty() && !after.servers.iter().any(|a| a.key == s.key)) {
            self.keys.lock().unwrap().remove(&old.key);
            let _ = crate::secrets::store().remove(&old.key);
        }
    }

    /// Un serveur tel que l'interface l'envoie, avec sa clé s'il en a une d'enregistrée à cette adresse.
    pub fn with_key(&self, mut server: Server) -> Result<Server> {
        if server.api_key.trim().is_empty() && !server.key.is_empty() {
            let saved = self.settings()?.servers.into_iter().find(|s| s.key == server.key && same_host(&s.base_url, &server.base_url));
            server.api_key = saved.map(|s| s.api_key).unwrap_or_default();
        }
        Ok(server)
    }

    /// Les clés étaient écrites en clair dans les réglages : elles rejoignent le rangement des secrets, et
    /// la base n'en garde pas la trace. Un échec les laisse où elles sont jusqu'au prochain démarrage.
    pub(super) fn move_keys(&self) -> Result<()> {
        let clear = self.kv_get("settings")?.and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok()).is_some_and(|v| {
            let written = |v: &serde_json::Value, name: &str| v[name].as_str().is_some_and(|k| !k.trim().is_empty());
            let servers = v["servers"].as_array().is_some_and(|all| all.iter().any(|s| written(s, "api_key")));
            servers || written(&v, "api_key") || written(&v, "embed_api_key")
        });
        if !clear {
            return Ok(());
        }
        self.with_conn(|c| Ok(c.execute_batch("PRAGMA secure_delete=ON;")?))?;
        self.save_settings(&self.settings()?)?;
        self.with_conn(|c| Ok(c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (Store, std::path::PathBuf) {
        let dir = crate::testing::temp_dir();
        (Store::open(&dir.join("t.db")).unwrap(), dir)
    }

    fn online(key: &str) -> Settings {
        let mut s = Settings::single("openai", "https://api.exemple.fr/v1", "m", 8192);
        s.servers[0].api_key = key.into();
        s
    }

    /// Ce que l'interface renvoie : les réglages tels qu'elle les a reçus.
    fn seen(store: &Store) -> Settings {
        Settings::from_json(serde_json::to_value(store.settings().unwrap()).unwrap())
    }

    #[test]
    fn a_key_is_kept_apart_and_never_shown() {
        let (store, dir) = store();
        store.save_settings(&online("cle-tres-secrete")).unwrap();
        assert!(!store.kv_get("settings").unwrap().unwrap().contains("cle-tres-secrete"));
        assert_eq!(store.settings().unwrap().servers[0].api_key, "cle-tres-secrete");
        let shown = seen(&store);
        assert!(shown.servers[0].api_key.is_empty() && !shown.servers[0].key.is_empty());
        // L'interface enregistre autre chose sans la connaître : elle reste, même après un redémarrage.
        store.save_settings(&shown).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        assert_eq!(store.settings().unwrap().servers[0].api_key, "cle-tres-secrete");
        assert_eq!(store.with_key(shown.servers[0].clone()).unwrap().api_key, "cle-tres-secrete");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_key_never_leaves_for_another_address() {
        let (store, dir) = store();
        store.save_settings(&online("cle")).unwrap();
        let mut moved = seen(&store);
        let reference = moved.servers[0].key.clone();
        moved.servers[0].base_url = "https://ailleurs.exemple.com/v1".into();
        assert_eq!(store.with_key(moved.servers[0].clone()).unwrap().api_key, "");
        store.save_settings(&moved).unwrap();
        assert_eq!((store.settings().unwrap().servers[0].api_key.as_str(), seen(&store).servers[0].key.as_str()), ("", ""));
        assert_eq!(crate::secrets::store().get(&reference), None, "la clé abandonnée ne reste pas rangée");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_new_key_replaces_the_old_one_and_a_removed_server_takes_its_own_away() {
        let (store, dir) = store();
        store.save_settings(&online("une")).unwrap();
        let first = seen(&store).servers[0].key.clone();
        store.save_settings(&online("deux")).unwrap();
        let second = seen(&store).servers[0].key.clone();
        assert_eq!((crate::secrets::store().get(&first), crate::secrets::store().get(&second).as_deref()), (None, Some("deux")));
        // Enregistrer des réglages lus ici, clé comprise, ne la range pas une seconde fois.
        store.save_settings(&store.settings().unwrap()).unwrap();
        assert_eq!(seen(&store).servers[0].key, second);
        store.save_settings(&Settings::default()).unwrap();
        assert_eq!(crate::secrets::store().get(&second), None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn keys_written_in_clear_move_out_of_the_database() {
        let (store, dir) = store();
        let mut old = serde_json::to_value(online("")).unwrap();
        old["servers"][0]["api_key"] = "cle-en-clair".into();
        store.kv_set("settings", &old.to_string()).unwrap();
        drop(store);
        let store = Store::open(&dir.join("t.db")).unwrap();
        assert_eq!(store.settings().unwrap().servers[0].api_key, "cle-en-clair");
        for file in std::fs::read_dir(&dir).unwrap().flatten().filter(|f| f.path().is_file()) {
            let bytes = std::fs::read(file.path()).unwrap();
            assert!(!bytes.windows(12).any(|w| w == b"cle-en-clair"), "{}", file.path().display());
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
