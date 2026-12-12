//! Instantanés de fichiers : avant que l'agent change des fichiers, Willy garde leur état d'avant,
//! pour pouvoir le remettre quand l'utilisateur reprend la conversation plus haut. Un dossier par
//! tour (l'id du message qui l'a lancé), dans le dossier de données :
//!
//! ```text
//! checkpoints/<session>/<tour>/manifest.json   ce qui a été gardé pendant ce tour, dans l'ordre
//!                              0.bak, 1.bak…   le contenu d'avant d'un fichier
//! ```
//!
//! Deux sortes d'entrées :
//! - un fichier, avant `write_file` ou `edit_file` : sa copie, ou rien s'il n'existait pas ;
//! - un arbre git, avant la première commande `bash` du tour : l'état de tout le dossier de travail
//!   (hors fichiers ignorés), écrit dans le dépôt sans toucher à son index ni à son historique.
//!   Aucune référence ne le retient : `git gc` peut le jeter au bout de deux semaines. Hors d'un
//!   dépôt git, ce que fait `bash` n'est pas couvert.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use crate::worktree::{git, git_env};

const MANIFEST: &str = "manifest.json";
/// Au-delà, un fichier n'est pas gardé (et ne sera pas restauré) : un instantané par tour finirait
/// par peser plus lourd que le projet.
const MAX_FILE_BYTES: u64 = 20_000_000;
/// Place que les copies d'une session peuvent prendre ; au-delà, les tours les plus anciens sont
/// oubliés : revenir aussi loin ne restaure plus leurs fichiers.
const MAX_SESSION_BYTES: u64 = 200_000_000;

/// Options de git pour garder et remettre les fichiers à l'octet près, sans conversion des fins de
/// ligne (un `.gitattributes` du dépôt s'applique quand même, comme pour tout checkout).
const EXACT: [&str; 2] = ["-c", "core.autocrlf=false"];

#[derive(Serialize, Deserialize)]
struct Entry {
    /// Chemin absolu du fichier ; pour un arbre, le dossier de travail.
    path: PathBuf,
    /// Fichier du dossier du tour qui garde le contenu d'avant ; None : le fichier n'existait pas.
    backup: Option<String>,
    /// Arbre git du dossier de travail avant une commande.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tree: Option<String>,
}

fn session_dir(data_dir: &Path, session_id: &str) -> PathBuf {
    data_dir.join("checkpoints").join(session_id)
}

fn read(dir: &Path) -> Vec<Entry> {
    std::fs::read_to_string(dir.join(MANIFEST)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn write(dir: &Path, entries: &[Entry]) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("dossier d'instantanés {}", dir.display()))?;
    std::fs::write(dir.join(MANIFEST), serde_json::to_string(entries)?)?;
    Ok(())
}

/// Garde l'état de `path` avant sa première modification dans le tour `turn`. Sans effet s'il est
/// déjà gardé pour ce tour : c'est l'état du début du tour qui compte.
pub fn save(data_dir: &Path, session_id: &str, turn: i64, path: &Path) -> Result<()> {
    let dir = session_dir(data_dir, session_id).join(turn.to_string());
    let mut entries = read(&dir);
    if entries.iter().any(|e| e.tree.is_none() && e.path == path) {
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
    entries.push(Entry { path: path.to_path_buf(), backup, tree: None });
    write(&dir, &entries)?;
    trim(data_dir, session_id, turn);
    Ok(())
}

/// Garde l'état du dossier de travail `root` avant la première commande du tour `turn`, s'il est
/// dans un dépôt git. Sans effet sinon, ou si c'est déjà fait pour ce tour.
pub fn save_tree(data_dir: &Path, session_id: &str, turn: i64, root: &Path) -> Result<()> {
    let dir = session_dir(data_dir, session_id).join(turn.to_string());
    let mut entries = read(&dir);
    if entries.iter().any(|e| e.tree.is_some() && e.path == root) || !crate::worktree::is_repo(root) {
        return Ok(());
    }
    let tree = snapshot_tree(root)?;
    entries.push(Entry { path: root.to_path_buf(), backup: None, tree: Some(tree) });
    write(&dir, &entries)
}

/// Écrit dans le dépôt l'arbre du dossier de travail tel qu'il est (fichiers nouveaux compris,
/// ignorés exclus) et renvoie son identifiant. Passe par un index à part : celui de l'utilisateur,
/// ses fichiers et son historique ne bougent pas.
fn snapshot_tree(root: &Path) -> Result<String> {
    let index = std::env::temp_dir().join(format!("willy-index-{}", uuid::Uuid::new_v4().simple()));
    // Partir de l'index existant évite de relire tout le dépôt. Pas si le dépôt convertit les fins
    // de ligne (`core.autocrlf`, courant sous Windows) : son index garde des contenus convertis,
    // et un fichier restauré n'aurait plus ses fins de ligne d'origine.
    let converts = git(root, &["config", "core.autocrlf"]).is_ok_and(|v| !matches!(v.trim(), "" | "false"));
    if !converts && let Ok(real) = git(root, &["rev-parse", "--git-path", "index"]) {
        let _ = std::fs::copy(root.join(real.trim()), &index);
    }
    let env = [("GIT_INDEX_FILE", index.as_os_str())];
    let tree = git_env(root, &[EXACT[0], EXACT[1], "add", "-A", "--", "."], &env).and_then(|_| git_env(root, &["write-tree"], &env));
    let _ = std::fs::remove_file(&index);
    Ok(tree?.trim().to_string())
}

/// Oublie les tours les plus anciens tant que les copies de la session dépassent leur place ; le
/// tour en cours reste.
fn trim(data_dir: &Path, session_id: &str, current: i64) {
    let size = |dir: &Path| -> u64 {
        std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()
    };
    let mut turns = turns_since(data_dir, session_id, i64::MIN);
    let mut total: u64 = turns.iter().map(|d| size(d)).sum();
    while total > MAX_SESSION_BYTES {
        // `turns_since` va du plus récent au plus ancien.
        let Some(oldest) = turns.pop() else { break };
        if oldest.file_name().and_then(|n| n.to_str()) == Some(&current.to_string()) {
            break;
        }
        total = total.saturating_sub(size(&oldest));
        let _ = std::fs::remove_dir_all(&oldest);
    }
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

/// L'état qu'un fichier doit retrouver.
#[derive(Debug, PartialEq)]
enum Target {
    /// Il n'existait pas.
    Absent,
    /// Sa copie, dans le dossier d'un tour.
    Backup(PathBuf),
    /// Son contenu dans un arbre git du dossier de travail `root`.
    Blob { root: PathBuf, tree: String, rel: String },
}

/// `path` relatif à `root`, écrit comme git l'écrit.
fn rel(root: &Path, path: &Path) -> Option<String> {
    Some(path.strip_prefix(root).ok()?.to_string_lossy().replace('\\', "/"))
}

/// Ce que chaque fichier doit redevenir pour retrouver l'état d'avant le tour `turn`. On défait du
/// plus récent au plus ancien : pour un même fichier, l'état le plus ancien l'emporte.
fn plan(data_dir: &Path, session_id: &str, turn: i64) -> BTreeMap<PathBuf, Target> {
    let mut targets: BTreeMap<PathBuf, Target> = BTreeMap::new();
    // L'arbre du dossier tel qu'il est maintenant, calculé une fois par dossier.
    let mut now: HashMap<PathBuf, Option<String>> = HashMap::new();
    for dir in turns_since(data_dir, session_id, turn) {
        for e in read(&dir).into_iter().rev() {
            let Some(tree) = e.tree else {
                let target = e.backup.map_or(Target::Absent, |name| Target::Backup(dir.join(name)));
                targets.insert(e.path, target);
                continue;
            };
            let root = e.path;
            let blob = |rel: &str| Target::Blob { root: root.clone(), tree: tree.clone(), rel: rel.to_string() };
            // Les fichiers déjà à défaire reviennent à ce qu'ils étaient dans cet arbre, plus ancien.
            for (path, target) in targets.iter_mut() {
                let Some(rel) = rel(&root, path) else { continue };
                if git(&root, &["cat-file", "-e", &format!("{tree}:./{rel}")]).is_ok() {
                    *target = blob(&rel);
                } else if git(&root, &["check-ignore", "-q", "--", &rel]).is_err() {
                    // Suivi par l'arbre et absent de lui : il n'existait pas. (Un fichier ignoré
                    // n'est pas dans l'arbre : sa copie reste la référence.)
                    *target = Target::Absent;
                }
            }
            // Et tout ce qui a changé depuis l'arbre, par une commande ou par l'utilisateur.
            let Some(current) = now.entry(root.clone()).or_insert_with(|| snapshot_tree(&root).ok()).clone() else { continue };
            let Ok(names) = git(&root, &["diff", "--relative", "--no-renames", "--name-status", "-z", &tree, &current]) else { continue };
            let mut parts = names.split('\0');
            while let (Some(status), Some(rel)) = (parts.next(), parts.next()) {
                // « A » : apparu depuis l'arbre.
                targets.insert(root.join(rel), if status == "A" { Target::Absent } else { blob(rel) });
            }
        }
    }
    // Rien à faire pour un fichier qui n'existait pas et n'existe toujours pas.
    targets.retain(|path, target| *target != Target::Absent || path.exists());
    targets
}

/// Fichiers que Willy peut remettre dans leur état d'avant le tour `turn`.
pub fn files_since(data_dir: &Path, session_id: &str, turn: i64) -> Vec<PathBuf> {
    plan(data_dir, session_id, turn).into_keys().collect()
}

/// Ce que `restore_since` changerait, en diff unifié (de l'état actuel vers l'état restauré). Les
/// fichiers y portent leur chemin relatif à `shown_from`.
pub fn preview_since(data_dir: &Path, session_id: &str, turn: i64, shown_from: &Path) -> String {
    let scratch = std::env::temp_dir().join(format!("willy-preview-{}", uuid::Uuid::new_v4().simple()));
    let mut out = String::new();
    for (path, target) in plan(data_dir, session_id, turn) {
        let name = rel(shown_from, &path).unwrap_or_else(|| path.to_string_lossy().to_string());
        let before = match &target {
            Target::Absent => None,
            Target::Backup(copy) => Some(copy.clone()),
            Target::Blob { root, tree, rel } => crate::worktree::git_raw(root, &["cat-file", "blob", &format!("{tree}:./{rel}")])
                .ok()
                .and_then(|bytes| std::fs::write(&scratch, bytes).ok())
                .map(|_| scratch.clone()),
        };
        let current = path.is_file().then_some(path.as_path());
        if let Ok(diff) = crate::worktree::diff_files(&name, current, before.as_deref()) {
            out.push_str(&diff);
        }
    }
    let _ = std::fs::remove_file(&scratch);
    out
}

fn apply(path: &Path, target: &Target) -> Result<()> {
    match target {
        Target::Absent => {
            if path.exists() {
                std::fs::remove_file(path)?;
            }
        }
        Target::Backup(copy) => {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(copy, path)?;
        }
        // `git restore` remet aussi le mode du fichier (exécutable ou non).
        Target::Blob { root, tree, rel } => {
            let literal = [("GIT_LITERAL_PATHSPECS", std::ffi::OsStr::new("1"))];
            git_env(root, &[EXACT[0], EXACT[1], "restore", &format!("--source={tree}"), "--worktree", "--", rel], &literal)?;
        }
    }
    Ok(())
}

/// Remet les fichiers dans leur état d'avant le tour `turn` (voir `plan`), puis jette les
/// instantanés utilisés. Renvoie les fichiers restaurés ; ceux qui n'ont pas pu l'être sont dans
/// `failed`.
pub fn restore_since(data_dir: &Path, session_id: &str, turn: i64) -> Restored {
    let mut out = Restored::default();
    for (path, target) in plan(data_dir, session_id, turn) {
        let list = if apply(&path, &target).is_ok() { &mut out.files } else { &mut out.failed };
        list.push(path);
    }
    discard_since(data_dir, session_id, turn);
    out
}

#[derive(Default, Debug)]
pub struct Restored {
    pub files: Vec<PathBuf>,
    pub failed: Vec<PathBuf>,
}

/// Jette les instantanés des tours à partir de `turn` : leurs messages ont été retirés du fil.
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

    /// Un dépôt git avec un commit, dans `data/project`.
    fn repo(data: &Path) -> PathBuf {
        let root = data.join("project");
        std::fs::write(root.join(".gitignore"), "ignored.log\n").unwrap();
        std::fs::write(root.join("a.txt"), "a0\n").unwrap();
        std::fs::write(root.join("gone.txt"), "là\n").unwrap();
        git(&root, &["init", "-q"]).unwrap();
        git(&root, &["add", "-A"]).unwrap();
        git(&root, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]).unwrap();
        root
    }

    #[test]
    fn what_a_command_changed_is_put_back_from_the_git_tree() {
        let data = temp();
        let root = repo(&data);
        let (a, gone, made, ignored) = (root.join("a.txt"), root.join("gone.txt"), root.join("sub/made.txt"), root.join("ignored.log"));
        // Un changement de l'utilisateur, pas encore commité : il fait partie de l'état d'avant.
        std::fs::write(&a, "a1\n").unwrap();
        let status = git(&root, &["status", "--porcelain"]).unwrap();

        // Tour 10 : write_file sur a.txt, puis une commande qui le change encore, supprime un
        // fichier, en crée un, et écrit un fichier ignoré.
        save(&data, "s", 10, &a).unwrap();
        std::fs::write(&a, "a2\n").unwrap();
        save_tree(&data, "s", 10, &root).unwrap();
        save_tree(&data, "s", 10, &root).unwrap();
        std::fs::write(&a, "a3\n").unwrap();
        std::fs::remove_file(&gone).unwrap();
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(&made, "créé\n").unwrap();
        std::fs::write(&ignored, "journal\n").unwrap();

        assert_eq!(files_since(&data, "s", 10), [a.clone(), gone.clone(), made.clone()]);
        let preview = preview_since(&data, "s", 10, &root);
        assert!(preview.contains("b/a.txt") && preview.contains("-a3") && preview.contains("+a1"), "{preview}");
        assert!(preview.contains("b/sub/made.txt") && preview.contains("-créé") && preview.contains("+là"), "{preview}");

        let r = restore_since(&data, "s", 10);
        assert_eq!((r.files.len(), r.failed.len()), (3, 0));
        // a.txt retrouve l'état d'avant le tour (pas celui d'avant la commande), le reste aussi.
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "a1\n");
        assert_eq!(std::fs::read_to_string(&gone).unwrap(), "là\n");
        assert!(!made.exists() && ignored.exists());
        // L'index et l'historique de l'utilisateur n'ont pas bougé.
        assert_eq!(git(&root, &["status", "--porcelain"]).unwrap(), status);
        assert!(files_since(&data, "s", 0).is_empty());
        std::fs::remove_dir_all(&data).ok();
    }

    #[test]
    fn a_file_written_after_a_command_goes_back_before_the_command() {
        let data = temp();
        let root = repo(&data);
        let a = root.join("a.txt");
        // La commande change a.txt, puis write_file le réécrit : sa copie garde l'état d'après la
        // commande, l'arbre celui d'avant. C'est l'arbre, plus ancien, qui l'emporte.
        save_tree(&data, "s", 10, &root).unwrap();
        std::fs::write(&a, "commande\n").unwrap();
        save(&data, "s", 10, &a).unwrap();
        std::fs::write(&a, "outil\n").unwrap();
        restore_since(&data, "s", 10);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "a0\n");
        std::fs::remove_dir_all(&data).ok();
    }

    #[test]
    fn line_endings_survive_in_a_repo_that_converts_them() {
        let data = temp();
        let root = repo(&data);
        // Le réglage par défaut de git sous Windows.
        git(&root, &["config", "core.autocrlf", "true"]).unwrap();
        let (unix, dos) = (root.join("a.txt"), root.join("dos.txt"));
        std::fs::write(&dos, "d0\r\n").unwrap();
        save_tree(&data, "s", 10, &root).unwrap();
        std::fs::write(&unix, "changé\n").unwrap();
        std::fs::write(&dos, "changé\r\n").unwrap();
        restore_since(&data, "s", 10);
        assert_eq!(std::fs::read(&unix).unwrap(), b"a0\n");
        assert_eq!(std::fs::read(&dos).unwrap(), b"d0\r\n");
        std::fs::remove_dir_all(&data).ok();
    }

    #[test]
    fn outside_a_git_repo_commands_are_not_covered() {
        let data = temp();
        save_tree(&data, "s", 10, &data.join("project")).unwrap();
        assert!(turns_since(&data, "s", 0).is_empty());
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
