//! Ce qui distingue, parmi les modifications de fichiers, celles qui méritent autant d'attention
//! qu'une commande : un fichier que Willy, git ou un agent CLI exécute de lui-même, ou qui se trouve
//! en fait hors du projet.

use super::fs::normalize;
use std::path::{Component, Path, PathBuf};

/// Dossiers et fichiers dont le contenu se lance tout seul : crochets et réglages de git, serveurs
/// MCP du projet, crochets et skills des agents.
const RUNS: [&str; 5] = [".git", ".mcp.json", ".claude", ".willy", ".husky"];

/// Pourquoi écrire `path` demande un accord même quand les modifications passent seules ; rien pour un
/// fichier ordinaire du projet.
pub fn guarded(root: &Path, path: &Path) -> Option<&'static str> {
    const OUTSIDE: &str = "hors du projet";
    const THROUGH_LINK: &str = "hors du projet, par un lien";
    const RUN: &str = "peut lancer des commandes";
    // « lien/../x » ne désigne pas le même fichier selon qu'on suit le lien ou non.
    if path.components().any(|c| c == Component::ParentDir) {
        return Some(OUTSIDE);
    }
    let (Some(real_root), Some(real_path)) = (real(root), real(path)) else { return Some(THROUGH_LINK) };
    let Ok(followed) = real_path.strip_prefix(&real_root) else {
        return Some(if path.starts_with(normalize(root)) { THROUGH_LINK } else { OUTSIDE });
    };
    // Le nom donné compte aussi : `.claude` peut être un lien vers un dossier ordinaire.
    let named = path.strip_prefix(root).unwrap_or(followed);
    (runs(followed) || runs(named)).then_some(RUN)
}

fn runs(path: &Path) -> bool {
    path.components().any(|c| {
        // Le disque d'un Mac confond majuscules et minuscules ; Windows, les points de la fin.
        let name = c.as_os_str().to_string_lossy().to_uppercase().to_lowercase();
        RUNS.contains(&name.trim_end_matches(['.', ' ']))
    })
}

/// Le fichier réellement écrit, liens suivis ; la fin du chemin peut ne pas exister encore. Rien si un
/// lien ne mène nulle part : y écrire créerait sa cible.
fn real(path: &Path) -> Option<PathBuf> {
    let mut missing = vec![];
    let mut at = path;
    loop {
        if let Ok(found) = at.canonicalize() {
            return Some(missing.iter().rev().fold(found, |p, name| p.join(name)));
        }
        if at.symlink_metadata().is_ok() {
            return None;
        }
        missing.push(at.file_name()?);
        at = at.parent()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_runs_by_itself_is_not_an_ordinary_edit() {
        let root = crate::testing::temp_dir();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        let why = |p: &str| guarded(&root, &root.join(p));

        for ordinary in ["src/a.rs", "neuf/dossier/b.rs", ".github/workflows/ci.yml", ".gitignore", "mcp.json"] {
            assert_eq!(why(ordinary), None, "{ordinary}");
        }
        for runs in [
            ".git/config",
            ".GIT/hooks/pre-commit",
            "sous/.git/config",
            ".mcp.json",
            ".MCP.json",
            ".claude/settings.json",
            ".willy/skills/x/SKILL.md",
            ".husky/pre-commit",
        ] {
            assert_eq!(why(runs), Some("peut lancer des commandes"), "{runs}");
        }
        assert_eq!(why("../ailleurs"), Some("hors du projet"));
        assert_eq!(guarded(&root, Path::new("/etc/hosts")), Some("hors du projet"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn links_are_followed() {
        use std::os::unix::fs::symlink;
        let base = crate::testing::temp_dir();
        let root = base.join(".claude/worktrees/projet");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(base.join("dehors")).unwrap();
        symlink(base.join("dehors"), root.join("lien")).unwrap();
        symlink(root.join(".git"), root.join("depot")).unwrap();
        symlink(base.join("rien"), root.join("pendant")).unwrap();

        // Le dossier du projet peut lui-même se trouver dans un dossier de la liste.
        assert_eq!(guarded(&root, &root.join("a.rs")), None);
        assert_eq!(guarded(&root, &root.join("lien/a.rs")), Some("hors du projet, par un lien"));
        assert_eq!(guarded(&root, &root.join("pendant")), Some("hors du projet, par un lien"));
        assert_eq!(guarded(&root, &root.join("depot/config")), Some("peut lancer des commandes"));
        std::fs::remove_dir_all(&base).unwrap();
    }
}
