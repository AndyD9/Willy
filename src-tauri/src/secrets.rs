//! Rangement des secrets de Willy : connexions OAuth des connecteurs, jetons et secrets de
//! client saisis dans les réglages.
//!
//! Ils vont dans le trousseau du système (Trousseau de macOS, Gestionnaire d'identifiants de
//! Windows, Secret Service sous Linux), une entrée par secret. Sans trousseau utilisable, et en
//! développement (un binaire recompilé n'a plus accès aux entrées du précédent sans redemander),
//! ils vont dans `secrets.json` du dossier de l'app (`willy_dir`), lisible par l'utilisateur seul ; ce qui s'y trouve
//! rejoint le trousseau dès qu'il l'accepte.

use anyhow::{bail, Context as _, Result};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

/// Un trousseau : le vrai, ou celui des tests.
pub trait Vault: Send + Sync {
    fn get(&self, key: &str) -> Option<String>;
    /// Faux si le trousseau n'a pas pris le secret (absent, verrouillé, refusé).
    fn set(&self, key: &str, value: &str) -> bool;
    /// Retirer un secret absent n'est pas une erreur.
    fn delete(&self, key: &str) -> Result<()>;
}

/// Le trousseau du système.
pub struct Keychain;

impl Keychain {
    fn entry(key: &str) -> Option<keyring::Entry> {
        keyring::Entry::new(crate::app_id::KEYCHAIN_SERVICE, key).ok()
    }
}

impl Vault for Keychain {
    fn get(&self, key: &str) -> Option<String> {
        Self::entry(key)?.get_password().ok()
    }

    fn set(&self, key: &str, value: &str) -> bool {
        Self::entry(key).is_some_and(|e| e.set_password(value).is_ok())
    }

    fn delete(&self, key: &str) -> Result<()> {
        match Self::entry(key).map(|e| e.delete_credential()) {
            Some(Err(keyring::Error::NoEntry)) | Some(Ok(())) | None => Ok(()),
            Some(Err(e)) => bail!("impossible de retirer le secret du trousseau : {e}"),
        }
    }
}

/// Comparaison sans sortie anticipée, pour ne rien laisser deviner d'un secret par le temps de réponse.
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Un jeton neuf, impossible à deviner.
pub fn token() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

pub struct SecretStore {
    vault: Option<Box<dyn Vault>>,
    /// Fichier de repli.
    path: PathBuf,
    /// Une modification du fichier à la fois : chacune le relit puis le réécrit en entier.
    file_lock: std::sync::Mutex<()>,
}

fn fallback_file() -> PathBuf {
    crate::tools::willy_dir().join("secrets.json")
}

/// Ce fichier garde-t-il des secrets de Willy, sous ce nom ou par un lien ? L'agent ne le lit pas :
/// il lit sans demander, et ce qu'il lit part dans la conversation, donc sur un téléphone relié.
pub fn holds(path: &std::path::Path) -> bool {
    same_file::is_same_file(path, fallback_file()).unwrap_or(false)
}

/// Le rangement de l'application.
pub fn store() -> Arc<SecretStore> {
    static STORE: OnceLock<Arc<SecretStore>> = OnceLock::new();
    STORE
        .get_or_init(|| {
            let path = fallback_file();
            let vault: Option<Box<dyn Vault>> = if cfg!(debug_assertions) { None } else { Some(Box::new(Keychain)) };
            Arc::new(SecretStore { vault, path, file_lock: Default::default() })
        })
        .clone()
}

impl SecretStore {
    /// Secrets rangés dans un fichier, sans trousseau.
    #[cfg(test)]
    pub fn file(path: PathBuf) -> Self {
        SecretStore { vault: None, path, file_lock: Default::default() }
    }

    #[cfg(test)]
    pub fn with_vault(vault: impl Vault + 'static, path: PathBuf) -> Self {
        SecretStore { vault: Some(Box::new(vault)), path, file_lock: Default::default() }
    }

    fn read_file(&self) -> HashMap<String, String> {
        std::fs::read_to_string(&self.path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    /// Écrit le fichier de repli ; vide, il est supprimé. L'écriture passe par un fichier voisin
    /// renommé à la fin : une lecture au même moment voit l'ancien contenu ou le nouveau, jamais
    /// un fichier à moitié écrit (qui serait lu comme vide, donc comme des secrets perdus).
    fn write_file(&self, all: &HashMap<String, String>) -> Result<()> {
        if all.is_empty() {
            return match std::fs::remove_file(&self.path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                _ => Ok(()),
            };
        }
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let draft = self.path.with_extension(format!("json.{}", uuid::Uuid::new_v4().simple()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        use std::io::Write;
        let written = (|| -> Result<()> {
            let mut file = options.open(&draft)?;
            file.write_all(serde_json::to_string_pretty(all)?.as_bytes())?;
            file.sync_all()?;
            Ok(std::fs::rename(&draft, &self.path)?)
        })();
        if written.is_err() {
            let _ = std::fs::remove_file(&draft);
        }
        written.with_context(|| format!("impossible d'écrire {}", self.path.display()))
    }

    fn remove_from_file(&self, key: &str) -> Result<()> {
        let _guard = self.file_lock.lock().unwrap();
        let mut all = self.read_file();
        if all.remove(key).is_some() {
            self.write_file(&all)?;
        }
        Ok(())
    }

    pub fn get(&self, key: &str) -> Option<String> {
        if let Some(value) = self.vault.as_ref().and_then(|v| v.get(key)) {
            return Some(value);
        }
        let value = self.read_file().remove(key)?;
        // Resté dans le fichier faute de trousseau à l'époque : il y passe dès que possible.
        if self.vault.as_ref().is_some_and(|v| v.set(key, &value)) {
            let _ = self.remove_from_file(key);
        }
        Some(value)
    }

    pub fn put(&self, key: &str, value: &str) -> Result<()> {
        if self.vault.as_ref().is_some_and(|v| v.set(key, value)) {
            return self.remove_from_file(key);
        }
        let _guard = self.file_lock.lock().unwrap();
        let mut all = self.read_file();
        all.insert(key.to_string(), value.to_string());
        self.write_file(&all)
    }

    pub fn remove(&self, key: &str) -> Result<()> {
        if let Some(v) = &self.vault {
            v.delete(key)?;
        }
        self.remove_from_file(key)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Trousseau en mémoire, qu'on peut verrouiller (`locked` : il refuse tout, comme un
    /// trousseau absent ou dont l'accès est refusé).
    #[derive(Clone, Default)]
    pub struct MemoryVault {
        pub items: Arc<Mutex<HashMap<String, String>>>,
        pub locked: Arc<Mutex<bool>>,
    }

    impl Vault for MemoryVault {
        fn get(&self, key: &str) -> Option<String> {
            if *self.locked.lock().unwrap() {
                return None;
            }
            self.items.lock().unwrap().get(key).cloned()
        }

        fn set(&self, key: &str, value: &str) -> bool {
            if *self.locked.lock().unwrap() {
                return false;
            }
            self.items.lock().unwrap().insert(key.into(), value.into());
            true
        }

        fn delete(&self, key: &str) -> Result<()> {
            self.items.lock().unwrap().remove(key);
            Ok(())
        }
    }

    #[test]
    fn two_secrets_are_the_same_only_if_every_letter_is() {
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", "abcd"));
    }

    fn temp_file() -> PathBuf {
        std::env::temp_dir().join(format!("willy-secrets-{}.json", uuid::Uuid::new_v4()))
    }

    #[test]
    fn secrets_live_in_the_vault_and_never_touch_the_file() {
        let (vault, path) = (MemoryVault::default(), temp_file());
        let store = SecretStore::with_vault(vault.clone(), path.clone());
        store.put("a", "secret-a").unwrap();
        assert_eq!(store.get("a").as_deref(), Some("secret-a"));
        assert_eq!(vault.items.lock().unwrap()["a"], "secret-a");
        assert!(!path.exists(), "un secret rangé dans le trousseau n'est pas écrit sur le disque");
        store.remove("a").unwrap();
        assert_eq!(store.get("a"), None);
        assert!(vault.items.lock().unwrap().is_empty());
        store.remove("a").unwrap();
    }

    #[test]
    fn a_locked_vault_falls_back_to_a_private_file_then_takes_the_secrets_back() {
        let (vault, path) = (MemoryVault::default(), temp_file());
        let store = SecretStore::with_vault(vault.clone(), path.clone());
        *vault.locked.lock().unwrap() = true;
        store.put("a", "secret-a").unwrap();
        store.put("b", "secret-b").unwrap();
        assert_eq!(store.get("a").as_deref(), Some("secret-a"));
        assert!(vault.items.lock().unwrap().is_empty());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        // Le trousseau revient : chaque secret lu y passe, et le fichier se vide puis disparaît.
        *vault.locked.lock().unwrap() = false;
        assert_eq!(store.get("a").as_deref(), Some("secret-a"));
        assert_eq!(vault.items.lock().unwrap()["a"], "secret-a");
        assert!(path.exists() && !std::fs::read_to_string(&path).unwrap().contains("secret-a"));
        // Une nouvelle valeur remplace celle du fichier au lieu de la laisser traîner.
        store.put("b", "secret-b2").unwrap();
        assert!(!path.exists());
        assert_eq!(store.get("b").as_deref(), Some("secret-b2"));
    }

    #[test]
    fn without_a_vault_everything_stays_in_the_file() {
        let path = temp_file();
        let store = SecretStore::file(path.clone());
        store.put("a", "secret-a").unwrap();
        assert_eq!(SecretStore::file(path.clone()).get("a").as_deref(), Some("secret-a"));
        store.remove("a").unwrap();
        assert!(!path.exists(), "le fichier vide est supprimé");
    }

    #[test]
    fn concurrent_writes_to_the_file_do_not_lose_secrets() {
        let store = Arc::new(SecretStore::file(temp_file()));
        let threads: Vec<_> = (0..16)
            .map(|i| {
                let store = store.clone();
                std::thread::spawn(move || store.put(&format!("k{i}"), "v").unwrap())
            })
            .collect();
        // Pendant ces écritures, un secret déjà rangé reste lisible à tout moment.
        store.put("stable", "v").unwrap();
        for _ in 0..200 {
            assert!(store.get("stable").is_some(), "lecture d'un fichier à moitié écrit");
        }
        threads.into_iter().for_each(|t| t.join().unwrap());
        assert!((0..16).all(|i| store.get(&format!("k{i}")).is_some()));
        store.remove("stable").unwrap();
        (0..16).for_each(|i| store.remove(&format!("k{i}")).unwrap());
    }

    /// Le vrai trousseau du système, avec une entrée de test retirée ensuite :
    /// `cargo test real_keychain -- --ignored`.
    #[test]
    #[ignore]
    fn real_keychain_round_trip() {
        let key = format!("test:{}", uuid::Uuid::new_v4());
        assert_eq!(Keychain.get(&key), None);
        assert!(Keychain.set(&key, "valeur"));
        assert_eq!(Keychain.get(&key).as_deref(), Some("valeur"));
        Keychain.delete(&key).unwrap();
        Keychain.delete(&key).unwrap();
        assert_eq!(Keychain.get(&key), None);
    }
}
