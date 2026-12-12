//! Instantanés de fichiers : avant que l'agent écrive dans un fichier (`write_file`, `edit_file`),
//! Willy garde son contenu d'avant, pour pouvoir le remettre quand l'utilisateur reprend la
//! conversation plus haut. Un dossier par tour (l'id du message qui l'a lancé), dans le dossier de
//! données :
//!
//! ```text
//! checkpoints/<session>/<tour>/manifest.json   les fichiers touchés pendant ce tour
//!                              0.bak, 1.bak…   leur contenu d'avant (absent : le fichier n'existait pas)
//! ```
//!
//! Ce que fait une commande `bash` n'est pas couvert : Willy ne sait pas quels fichiers elle touche.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MANIFEST: &str = "manifest.json";
/// Au-delà, un fichier n'est pas gardé (et ne sera pas restauré) : un instantané par tour finirait
/// par peser plus lourd que le projet.
const MAX_FILE_BYTES: u64 = 20_000_000;

#[derive(Serialize, Deserialize)]
struct Entry {
    /// Chemin absolu du fichier.
    path: PathBuf,
    /// Fichier du dossier du tour qui garde le contenu d'avant ; None : le fichier n'existait pas.
    backup: Option<String>,
}

fn session_dir(data_dir: &Path, session_id: &str) -> PathBuf {
    data_dir.join("checkpoints").join(session_id)
}

fn read(dir: &Path) -> Vec<Entry> {
    std::fs::read_to_string(dir.join(MANIFEST)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Garde l'état de `path` avant sa première modification dans le tour `turn`. Sans effet s'il est
/// déjà gardé pour ce tour : c'est l'état du début du tour qui compte.
pub fn save(data_dir: &Path, session_id: &str, turn: i64, path: &Path) -> Result<()> {
    let dir = session_dir(data_dir, session_id).join(turn.to_string());
    let mut entries = read(&dir);
    if entries.iter().any(|e| e.path == path) {
        return Ok(());
    }
    let backup = match std::fs::metadata(path) {
        Ok(m) if m.is_file() && m.len() <= MAX_FILE_BYTES => Some(format!("{}.bak", entries.len())),
        // Trop lourd, ou pas un fichier : on ne saura pas le remettre, donc on ne le promet pas.
        Ok(_) => return Ok(()),
        Err(_) => None,
    };
    std::fs::create_dir_all(&dir).with_context(|| format!("dossier d'instantanés {}", dir.display()))?;
    if let Some(name) = &backup {
        std::fs::copy(path, dir.join(name)).with_context(|| format!("instantané de {}", path.display()))?;
    }
    entries.push(Entry { path: path.to_path_buf(), backup });
    std::fs::write(dir.join(MANIFEST), serde_json::to_string(&entries)?)?;
    Ok(())
}

/// Dossiers des tours à partir de `turn`, du plus récent au plus ancien.
fn turns_since(data_dir: &Path, session_id: &str, turn: i64) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(session_dir(data_dir, session_id)) else { return Vec::new() };
    let mut turns: Vec<(i64, PathBuf)> = read
        .filter_map(|e| e.ok())
        .filter_map(|e| Some((e.file_name().to_str()?.parse::<i64>().ok()?, e.path())))
        .filter(|(id, _)| *id >= turn)
        .collect();
    turns.sort_by_key(|(id, _)| std::cmp::Reverse(*id));
    turns.into_iter().map(|(_, dir)| dir).collect()
}

/// Fichiers que Willy peut remettre dans leur état d'avant le tour `turn`, sans doublon.
pub fn files_since(data_dir: &Path, session_id: &str, turn: i64) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = Vec::new();
    for dir in turns_since(data_dir, session_id, turn) {
        for e in read(&dir) {
            if !files.contains(&e.path) {
                files.push(e.path);
            }
        }
    }
    files.sort();
    files
}

/// Remet les fichiers dans leur état d'avant le tour `turn` : du tour le plus récent au plus
/// ancien, chaque fichier retrouve son contenu d'avant, ou disparaît s'il n'existait pas. Les
/// instantanés utilisés sont ensuite jetés. Renvoie les fichiers restaurés ; ceux qui n'ont pas pu
/// l'être sont dans `failed`.
pub fn restore_since(data_dir: &Path, session_id: &str, turn: i64) -> Restored {
    let mut out = Restored::default();
    for dir in turns_since(data_dir, session_id, turn) {
        for e in read(&dir) {
            let done = match &e.backup {
                Some(name) => std::fs::copy(dir.join(name), &e.path).map(|_| ()),
                None if e.path.exists() => std::fs::remove_file(&e.path),
                None => Ok(()),
            };
            let list = if done.is_ok() { &mut out.files } else { &mut out.failed };
            if !list.contains(&e.path) {
                list.push(e.path);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    // Un fichier remis par un tour plus ancien après un échec n'est pas à signaler.
    out.failed.retain(|p| !out.files.contains(p));
    out.files.sort();
    out
}

#[derive(Default, Debug)]
pub struct Restored {
    pub files: Vec<PathBuf>,
    pub failed: Vec<PathBuf>,
}

/// Jette les instantanés des tours à partir de `turn` : leurs messages ont été retirés du fil sans
/// que les fichiers soient restaurés.
pub fn discard_since(data_dir: &Path, session_id: &str, turn: i64) {
    for dir in turns_since(data_dir, session_id, turn) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Jette tous les instantanés d'une session supprimée.
pub fn forget(data_dir: &Path, session_id: &str) {
    let _ = std::fs::remove_dir_all(session_dir(data_dir, session_id));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("project")).unwrap();
        dir
    }

    #[test]
    fn files_go_back_to_their_state_before_the_turn() {
        let data = temp();
        let (kept, created) = (data.join("project/kept.txt"), data.join("project/created.txt"));
        std::fs::write(&kept, "avant").unwrap();

        // Tour 10 : un fichier modifié deux fois, un fichier créé.
        save(&data, "s", 10, &kept).unwrap();
        std::fs::write(&kept, "tour 10").unwrap();
        save(&data, "s", 10, &kept).unwrap();
        save(&data, "s", 10, &created).unwrap();
        std::fs::write(&created, "nouveau").unwrap();
        // Tour 20 : le premier fichier encore modifié.
        save(&data, "s", 20, &kept).unwrap();
        std::fs::write(&kept, "tour 20").unwrap();

        assert_eq!(files_since(&data, "s", 20), std::slice::from_ref(&kept));
        assert_eq!(files_since(&data, "s", 10), [created.clone(), kept.clone()]);

        // Revenir au tour 20 ne défait que lui.
        let r = restore_since(&data, "s", 20);
        assert_eq!((r.files, r.failed.len()), (vec![kept.clone()], 0));
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "tour 10");
        assert!(created.exists());

        // Revenir au tour 10 remet l'état d'origine : le fichier créé disparaît.
        restore_since(&data, "s", 10);
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "avant");
        assert!(!created.exists());
        assert!(files_since(&data, "s", 0).is_empty());
        std::fs::remove_dir_all(&data).ok();
    }

    #[test]
    fn discarded_snapshots_restore_nothing() {
        let data = temp();
        let file = data.join("project/a.txt");
        std::fs::write(&file, "avant").unwrap();
        save(&data, "s", 10, &file).unwrap();
        save(&data, "s", 20, &file).unwrap();
        std::fs::write(&file, "après").unwrap();

        discard_since(&data, "s", 20);
        assert_eq!(files_since(&data, "s", 0), std::slice::from_ref(&file));
        forget(&data, "s");
        assert!(restore_since(&data, "s", 0).files.is_empty());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "après");
        std::fs::remove_dir_all(&data).ok();
    }
}
