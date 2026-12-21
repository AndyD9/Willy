//! Les petits fichiers JSON que l'app garde à côté de sa base (objectifs, réglages de la machine, canevas).
//!
//! Un fichier illisible n'est pas un fichier absent : le prendre pour vide l'effacerait au prochain
//! enregistrement. Il est donc copié à côté (`….illisible`) avant d'être remplacé.

use anyhow::{Context, Result};
use serde::{Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq)]
pub enum Read<T> {
    Missing,
    Found(T),
    /// Présent mais illisible ; une copie en est gardée.
    Broken,
}

pub fn read<T: DeserializeOwned>(path: &Path) -> Read<T> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Read::Missing,
        Err(e) => {
            eprintln!("{} ne peut pas être lu : {e}", path.display());
            return Read::Broken;
        }
    };
    match serde_json::from_slice(&bytes) {
        Ok(value) => Read::Found(value),
        Err(e) => {
            let aside = set_aside(path);
            // Une seule fois par contenu : l'état de la machine se relit souvent.
            if std::fs::read(&aside).ok().as_deref() != Some(&bytes) {
                eprintln!("{} est illisible ({e}) : copie gardée dans {}", path.display(), aside.display());
                std::fs::write(&aside, &bytes).ok();
            }
            Read::Broken
        }
    }
}

fn set_aside(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".illisible");
    path.with_file_name(name)
}

/// Écrit d'un coup, par un fichier voisin : une interruption laisse l'ancien intact.
pub fn write<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<()> {
    let save = || -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(value)? + "\n")?;
        std::fs::rename(tmp, path)?;
        Ok(())
    };
    save().with_context(|| format!("impossible d'enregistrer {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_file_is_not_an_empty_one_and_is_kept_aside() {
        let dir = std::env::temp_dir().join(format!("willy-json-{}", uuid::Uuid::new_v4()));
        let path = dir.join("sous-dossier").join("liste.json");
        assert_eq!(read::<Vec<u32>>(&path), Read::Missing);
        write(&path, &[1, 2]).unwrap();
        assert_eq!(read(&path), Read::Found(vec![1, 2]));
        std::fs::write(&path, "[1, 2").unwrap();
        assert_eq!(read::<Vec<u32>>(&path), Read::Broken);
        write(&path, &[3]).unwrap();
        assert_eq!(read(&path), Read::Found(vec![3]));
        assert_eq!(std::fs::read_to_string(path.with_file_name("liste.json.illisible")).unwrap(), "[1, 2");
        std::fs::remove_dir_all(&dir).ok();
    }
}
