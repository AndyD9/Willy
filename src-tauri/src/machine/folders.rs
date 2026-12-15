//! Dossiers du Mac donnés à la machine, sur demande : par défaut, elle ne voit de ton Mac que le
//! dossier d'échange. Un dossier donné apparaît dans `~/Mac/<nom>`, en lecture seule sauf accord
//! pour écrire. Il se donne et se retire machine allumée (voir `Vm::set_folders`).

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

/// Étiquette du partage, et où la machine le monte.
pub const TAG_MAC: &str = "mac";
pub const GUEST_MAC: &str = "/home/willy/Mac";
/// Longueur au plus d'un nom sous `~/Mac` (NAME_MAX laisse de la marge).
const NAME_MAX: usize = 80;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Folder {
    /// Nom sous `~/Mac` dans la machine.
    pub name: String,
    /// Chemin absolu sur le Mac.
    pub path: String,
    /// La machine peut y écrire.
    pub write: bool,
}

/// Le chemin donné par l'agent ou par toi : `~` développé, puis le vrai chemin (liens suivis).
pub fn resolve(path: &str, home: &Path) -> Result<PathBuf> {
    let path = path.trim();
    let raw = match path.strip_prefix('~') {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(path),
    };
    if !raw.is_absolute() {
        bail!("donne un chemin complet sur le Mac (/Users/… ou ~/…) : {path}");
    }
    let real = raw.canonicalize().map_err(|_| anyhow::anyhow!("dossier introuvable sur le Mac : {path}"))?;
    if !real.is_dir() {
        bail!("ce n'est pas un dossier : {path}");
    }
    Ok(real)
}

/// Ce qui n'entre jamais dans la machine, même avec ton accord : ton dossier personnel entier ou
/// ce qui le contient, `~/Library`, les dossiers cachés (`~/.ssh`…), les données de l'app.
/// Seul ce qui est dans ton dossier personnel, ou sur un disque de `/Volumes`, peut être donné.
pub fn check(path: &Path, home: &Path, data_dir: &Path) -> Result<()> {
    let shown = shown(path, home);
    let inside = |root: &Path| path.starts_with(root) && path != root;
    if !inside(home) && !inside(Path::new("/Volumes")) {
        bail!("seuls les dossiers de ton dossier personnel (ou d'un disque externe) peuvent être donnés à la machine, pas {shown}");
    }
    if path.starts_with(home.join("Library")) || path.starts_with(data_dir) || data_dir.starts_with(path) {
        bail!("{shown} reste hors de la machine : il contient des réglages ou des données d'applications");
    }
    let hidden = path.strip_prefix(home).unwrap_or(path).components().any(|c| matches!(c, Component::Normal(n) if n.to_string_lossy().starts_with('.')));
    if hidden {
        bail!("{shown} reste hors de la machine : les dossiers cachés gardent souvent des clés et des mots de passe");
    }
    Ok(())
}

/// `~/Documents/Factures` plutôt que `/Users/…/Documents/Factures`.
pub fn shown(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// Le nom du dossier sous `~/Mac` : son propre nom, sans ce qu'un système de fichiers refuse,
/// rendu unique (« Photos 2 »).
fn name_for(path: &Path, taken: &[Folder]) -> String {
    let base: String = path
        .file_name()
        .map(|n| n.to_string_lossy().replace(['/', ':', '\0'], "-"))
        .unwrap_or_default()
        .trim_start_matches('.')
        .chars()
        .take(NAME_MAX)
        .collect();
    let base = if base.trim().is_empty() { "dossier".to_string() } else { base.trim().to_string() };
    let mut name = base.clone();
    let mut n = 2;
    while taken.iter().any(|f| f.name == name) {
        name = format!("{base} {n}");
        n += 1;
    }
    name
}

/// Donne `path` (déjà vérifié) : ajouté, ou ses droits changés s'il y est déjà.
pub fn put(list: &mut Vec<Folder>, path: &Path, write: bool) -> Folder {
    let p = path.to_string_lossy().into_owned();
    if let Some(f) = list.iter_mut().find(|f| f.path == p) {
        f.write = write;
        return f.clone();
    }
    let folder = Folder { name: name_for(path, list), path: p, write };
    list.push(folder.clone());
    folder
}

/// Pour le prompt de l'agent : ce qu'il voit de ton Mac, en plus du dossier d'échange.
pub fn prompt_lines(list: &[Folder], home: &Path) -> String {
    list.iter()
        .map(|f| {
            let mode = if f.write { "read and write" } else { "read only" };
            format!("- ~/Mac/{} ({mode}): the user's {}\n", f.name, shown(Path::new(&f.path), home))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_folders_inside_home_and_not_secret_ones_are_given() {
        let home = Path::new("/Users/demo");
        let data = Path::new("/Users/demo/Library/Application Support/dev.willy.app");
        let ok = |p: &str| check(Path::new(p), home, data).is_ok();
        assert!(ok("/Users/demo/Documents/Factures"));
        assert!(ok("/Volumes/Photos/2026"));
        for refused in [
            "/",
            "/Users",
            "/Users/demo",
            "/Users/autre/Documents",
            "/Users/demo/Library/Mail",
            "/Users/demo/.ssh",
            "/Users/demo/Documents/.git",
            "/Volumes",
            "/etc",
        ] {
            assert!(!ok(refused), "{refused}");
        }
    }

    // Sous Windows, un chemin canonique (`\\?\C:\…`) ne coupe pas aux « / » : sans objet, la
    // machine ne tourne que sur macOS.
    #[cfg(unix)]
    #[test]
    fn paths_resolve_from_home() {
        let home = std::env::temp_dir().join(format!("willy-home-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(home.join("Documents/Factures")).unwrap();
        let real = home.canonicalize().unwrap();
        assert_eq!(resolve("~/Documents/Factures", &home).unwrap(), real.join("Documents/Factures"));
        assert_eq!(resolve(" ~/Documents/../Documents ", &home).unwrap(), real.join("Documents"));
        assert!(resolve("Documents", &home).is_err());
        assert!(resolve("~/Absent", &home).is_err());
        std::fs::write(home.join("note.txt"), "x").unwrap();
        assert!(resolve("~/note.txt", &home).is_err());
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn names_are_unique_and_rights_can_change() {
        let mut list = vec![];
        let a = put(&mut list, Path::new("/Users/demo/Photos"), false);
        let b = put(&mut list, Path::new("/Volumes/Disque/Photos"), false);
        let c = put(&mut list, Path::new("/Users/demo/.cache"), false);
        assert_eq!((a.name.as_str(), b.name.as_str(), c.name.as_str()), ("Photos", "Photos 2", "cache"));
        let again = put(&mut list, Path::new("/Users/demo/Photos"), true);
        assert_eq!((again.name.as_str(), again.write, list.len()), ("Photos", true, 3));
        let home = Path::new("/Users/demo");
        assert_eq!(prompt_lines(&list[..1], home), "- ~/Mac/Photos (read and write): the user's ~/Photos\n");
    }
}
