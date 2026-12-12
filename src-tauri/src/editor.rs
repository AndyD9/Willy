//! Éditeur de fichier de l'interface : l'utilisateur ouvre un fichier texte du dossier de la
//! session, le retouche et l'enregistre, sans passer par le modèle (un `.env`, une valeur de
//! configuration).

use crate::tools;
use anyhow::{bail, Context, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Au-delà, le champ de texte de l'interface peine.
const MAX_BYTES: u64 = 2_000_000;

#[derive(Serialize, Debug)]
pub struct Opened {
    /// Chemin relatif au dossier de la session.
    pub path: String,
    /// Chemin complet, pour le montrer dans le gestionnaire de fichiers.
    pub abs: String,
    pub text: String,
    /// Empreinte du contenu lu : `save` refuse d'écraser un fichier qui a changé depuis.
    pub version: String,
}

fn version(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn locate(root: &Path, path: &str) -> Result<PathBuf> {
    let root = tools::resolve(root, ".");
    let file = tools::resolve(&root, path);
    if !file.starts_with(&root) {
        bail!("{} est hors du dossier de la session", file.display());
    }
    Ok(file)
}

pub fn open(root: &Path, path: &str) -> Result<Opened> {
    let file = locate(root, path)?;
    let meta = std::fs::metadata(&file).with_context(|| format!("impossible de lire {}", file.display()))?;
    if !meta.is_file() {
        bail!("{} n'est pas un fichier", file.display());
    }
    if meta.len() > MAX_BYTES {
        bail!("{} est trop gros pour être modifié ici ({} Mo)", file.display(), meta.len() / 1_000_000);
    }
    let bytes = std::fs::read(&file)?;
    let version = version(&bytes);
    let Ok(text) = String::from_utf8(bytes) else {
        bail!("{} n'est pas un fichier texte", file.display());
    };
    let rel = file.strip_prefix(tools::resolve(root, ".")).unwrap_or(&file);
    Ok(Opened { path: rel.to_string_lossy().into(), abs: file.to_string_lossy().into(), text, version })
}

/// Enregistre `text` et renvoie la nouvelle empreinte. `None`, sans rien écrire, si le fichier
/// n'est plus celui qui a été lu (`expected`) : l'agent ou un autre éditeur l'a changé entre-temps.
/// `force` écrase quand même.
pub fn save(root: &Path, path: &str, text: &str, expected: &str, force: bool) -> Result<Option<String>> {
    let file = locate(root, path)?;
    let disk = std::fs::read(&file).ok();
    if !force && disk.as_deref().map(version).as_deref() != Some(expected) {
        return Ok(None);
    }
    // Le champ de texte de l'interface ne rend que des « \n » : un fichier en CRLF le reste.
    let crlf = disk.is_some_and(|d| d.windows(2).any(|w| w == b"\r\n"));
    let text = if crlf { text.replace("\r\n", "\n").replace('\n', "\r\n") } else { text.to_string() };
    std::fs::write(&file, &text).with_context(|| format!("impossible d'écrire {}", file.display()))?;
    Ok(Some(version(text.as_bytes())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("willy-editor-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn saves_what_was_opened() {
        let d = dir();
        std::fs::write(d.join(".env"), "KEY=old\n").unwrap();
        let f = open(&d, ".env").unwrap();
        assert_eq!((f.path.as_str(), f.text.as_str()), (".env", "KEY=old\n"));
        let v = save(&d, ".env", "KEY=new\n", &f.version, false).unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(d.join(".env")).unwrap(), "KEY=new\n");
        // L'empreinte rendue permet d'enregistrer de nouveau.
        assert!(save(&d, ".env", "KEY=newer\n", &v, false).unwrap().is_some());
    }

    #[test]
    fn refuses_to_overwrite_a_file_changed_since() {
        let d = dir();
        std::fs::write(d.join("a.txt"), "un\n").unwrap();
        let f = open(&d, "a.txt").unwrap();
        std::fs::write(d.join("a.txt"), "deux\n").unwrap();
        assert!(save(&d, "a.txt", "trois\n", &f.version, false).unwrap().is_none());
        assert_eq!(std::fs::read_to_string(d.join("a.txt")).unwrap(), "deux\n");
        assert!(save(&d, "a.txt", "trois\n", &f.version, true).unwrap().is_some());
        assert_eq!(std::fs::read_to_string(d.join("a.txt")).unwrap(), "trois\n");
    }

    #[test]
    fn keeps_crlf_line_endings() {
        let d = dir();
        std::fs::write(d.join("a.ini"), "a=1\r\nb=2\r\n").unwrap();
        let f = open(&d, "a.ini").unwrap();
        save(&d, "a.ini", "a=1\nb=3\n", &f.version, false).unwrap().unwrap();
        assert_eq!(std::fs::read(d.join("a.ini")).unwrap(), b"a=1\r\nb=3\r\n");
    }

    #[test]
    fn refuses_what_it_cannot_edit() {
        let d = dir();
        std::fs::write(d.join("image.bin"), [0xff, 0xfe, 0x00]).unwrap();
        assert!(open(&d, "image.bin").is_err());
        assert!(open(&d, ".").is_err());
        assert!(open(&d, "../ailleurs.txt").is_err());
        assert!(save(&d, "../ailleurs.txt", "x", "", true).is_err());
    }

    #[test]
    fn finds_files_git_ignores() {
        let d = dir();
        std::fs::create_dir_all(d.join("node_modules/pkg")).unwrap();
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::create_dir(d.join(".git")).unwrap();
        std::fs::write(d.join(".gitignore"), ".env\nnode_modules\n").unwrap();
        std::fs::write(d.join(".env"), "A=1\n").unwrap();
        std::fs::write(d.join("src/.env"), "B=2\n").unwrap();
        std::fs::write(d.join("node_modules/pkg/.env"), "C=3\n").unwrap();
        let found = tools::search_editable(&d, "env");
        assert!(found.contains(&".env".to_string()) && found.iter().any(|p| p.ends_with("src/.env") || p.ends_with("src\\.env")), "{found:?}");
        assert!(!found.iter().any(|p| p.contains("node_modules")), "{found:?}");
        // L'autocomplétion des pièces jointes, elle, suit git.
        assert!(!tools::search_paths(&d, "env").contains(&".env".to_string()));
    }
}
