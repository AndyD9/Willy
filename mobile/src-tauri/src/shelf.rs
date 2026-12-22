//! Ce que le téléphone garde : sa clé, le Mac auquel il est relié, et de quoi montrer quelque chose
//! quand le Mac ne répond pas.

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use willy_remote::iroh::{EndpointId, SecretKey};
use willy_remote::key_text;

/// Le Mac auquel ce téléphone est relié.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mac {
    pub key: EndpointId,
    pub name: String,
    /// Version de Willy, à la dernière liaison.
    pub willy: String,
}

/// Début du nom d'une conversation gardée, et combien restent lisibles sans le Mac.
const SESSION: &str = "session-";
const SESSIONS: usize = 10;

pub struct Shelf {
    dir: PathBuf,
}

impl Shelf {
    pub fn new(dir: PathBuf) -> Result<Self> {
        let shelf = Shelf { dir };
        shelf.make_kept().context("dossier de l'app inaccessible")?;
        Ok(shelf)
    }

    fn make_kept(&self) -> Result<()> {
        std::fs::create_dir_all(self.dir.join("kept"))?;
        out_of_backups(&self.dir.join("kept"))
    }

    pub fn mac(&self) -> Option<Mac> {
        serde_json::from_str(&std::fs::read_to_string(self.dir.join("mac.json")).ok()?).ok()
    }

    pub fn set_mac(&self, mac: &Mac) -> Result<()> {
        write(&self.dir.join("mac.json"), serde_json::to_string(mac)?.as_bytes())
    }

    /// Oublie le Mac, ce qu'on savait de lui, et la clé qu'il connaît : revenir demande un nouveau QR code.
    pub fn forget(&self) -> Result<()> {
        let _ = std::fs::remove_file(self.dir.join("mac.json"));
        std::fs::remove_dir_all(self.dir.join("kept"))?;
        self.make_kept()?;
        key::remove(&self.dir)
    }

    /// La clé de ce téléphone, créée la première fois. Illisible n'est pas absente : en créer une autre
    /// romprait la liaison avec le Mac sans le dire.
    pub fn key(&self) -> Result<SecretKey> {
        if let Some(text) = key::read(&self.dir)? {
            return text.trim().parse().ok().context("la clé de ce téléphone est abîmée");
        }
        let key = SecretKey::generate();
        key::write(&self.dir, &key_text(&key))?;
        Ok(key)
    }

    pub fn keep(&self, name: &str, text: &str) -> Result<()> {
        write(&self.kept_file(name)?, text.as_bytes())?;
        if name.starts_with(SESSION) {
            self.prune()?;
        }
        Ok(())
    }

    /// Ne garde que les dernières conversations ouvertes.
    fn prune(&self) -> Result<()> {
        let mut sessions = vec![];
        for file in std::fs::read_dir(self.dir.join("kept"))? {
            let file = file?;
            if file.file_name().to_string_lossy().starts_with(SESSION) {
                sessions.push((file.metadata()?.modified()?, file.path()));
            }
        }
        sessions.sort();
        for (_, old) in sessions.iter().rev().skip(SESSIONS) {
            std::fs::remove_file(old)?;
        }
        Ok(())
    }

    pub fn kept(&self, name: &str) -> Result<Option<String>> {
        Ok(std::fs::read_to_string(self.kept_file(name)?).ok())
    }

    fn kept_file(&self, name: &str) -> Result<PathBuf> {
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            bail!("nom refusé : {name}");
        }
        Ok(self.dir.join("kept").join(name))
    }
}

/// Écrit d'un coup : une app arrêtée au milieu laisse l'ancien contenu, pas une moitié.
fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let part = path.with_extension("part");
    std::fs::write(&part, bytes)?;
    Ok(std::fs::rename(part, path)?)
}

/// Le trousseau de l'iPhone. La clé ne se lit que téléphone déverrouillé, et ne suit ni une sauvegarde ni
/// un changement d'appareil : un autre iPhone se relie lui-même.
#[cfg(target_os = "ios")]
mod key {
    use anyhow::{Context as _, Result};
    use security_framework::access_control::{ProtectionMode, SecAccessControl};
    use security_framework::base::Error;
    use security_framework::passwords::{PasswordOptions, delete_generic_password, generic_password, set_generic_password_options};
    use std::path::Path;

    const SERVICE: &str = "dev.willy.mobile";
    const ACCOUNT: &str = "remote:key";
    /// `errSecItemNotFound`.
    const ABSENT: i32 = -25300;

    fn found<T>(result: Result<T, Error>) -> Result<Option<T>> {
        match result {
            Ok(x) => Ok(Some(x)),
            Err(e) if e.code() == ABSENT => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn read(_: &Path) -> Result<Option<String>> {
        let bytes = found(generic_password(PasswordOptions::new_generic_password(SERVICE, ACCOUNT)))?;
        bytes.map(|b| String::from_utf8(b).context("clé illisible")).transpose()
    }

    pub fn write(_: &Path, text: &str) -> Result<()> {
        let mut options = PasswordOptions::new_generic_password(SERVICE, ACCOUNT);
        options
            .set_access_control(SecAccessControl::create_with_protection(Some(ProtectionMode::AccessibleWhenUnlockedThisDeviceOnly), 0)?);
        Ok(set_generic_password_options(text.as_bytes(), options)?)
    }

    pub fn remove(_: &Path) -> Result<()> {
        found(delete_generic_password(SERVICE, ACCOUNT)).map(drop)
    }
}

/// Les conversations gardées ne partent pas dans les sauvegardes de l'iPhone.
#[cfg(target_os = "ios")]
fn out_of_backups(dir: &Path) -> Result<()> {
    use objc2_foundation::{NSNumber, NSString, NSURL, NSURLIsExcludedFromBackupKey};
    let url = NSURL::fileURLWithPath(&NSString::from_str(&dir.to_string_lossy()));
    // Sûr : la clé est une constante du système, et elle attend un nombre.
    unsafe { url.setResourceValue_forKey_error(Some(&NSNumber::new_bool(true)), NSURLIsExcludedFromBackupKey) }
        .map_err(|e| anyhow::anyhow!("{}", e.localizedDescription()))
}

#[cfg(not(target_os = "ios"))]
fn out_of_backups(_: &Path) -> Result<()> {
    Ok(())
}

/// L'essai sur un Mac : un fichier lisible par l'utilisateur seul. Recompilée, l'app n'aurait plus accès
/// à son entrée du trousseau sans redemander.
#[cfg(not(target_os = "ios"))]
mod key {
    use anyhow::Result;
    use std::io::{ErrorKind, Write as _};
    use std::path::Path;

    pub fn read(dir: &Path) -> Result<Option<String>> {
        match std::fs::read_to_string(dir.join("key")) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn write(dir: &Path, text: &str) -> Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        Ok(options.open(dir.join("key"))?.write_all(text.as_bytes())?)
    }

    pub fn remove(dir: &Path) -> Result<()> {
        match std::fs::remove_file(dir.join("key")) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}
