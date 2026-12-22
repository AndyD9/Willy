//! Où sont les programmes des agents : dans le PATH du terminal de l'utilisateur, ou embarqués par une app.

use std::path::{Path, PathBuf};
#[cfg(not(windows))]
use std::time::Duration;

/// Extensions essayées pour trouver un programme (sous Windows, npm installe des `.cmd`).
const EXTENSIONS: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ".bat", ""] } else { &[""] };

/// Cherche `command` dans les dossiers donnés, avec chacune des extensions. Un chemin (avec un
/// séparateur) est pris tel quel.
fn find_in(command: &str, dirs: impl Iterator<Item = PathBuf>, extensions: &[&str]) -> Option<PathBuf> {
    let with_ext = |base: &Path| {
        extensions.iter().map(|ext| PathBuf::from(format!("{}{ext}", base.display()))).find(|p| p.is_file())
    };
    if command.contains(['/', '\\']) {
        return with_ext(Path::new(command));
    }
    dirs.filter(|d| !d.as_os_str().is_empty()).find_map(|dir| with_ext(&dir.join(command)))
}

/// Le programme d'un agent, s'il est installé et complet : celui du PATH, sinon celui qu'une app
/// embarque (`bundled`).
pub fn find(command: &str) -> Option<PathBuf> {
    complete_or_bundled(command, in_path(command))
}

pub(super) fn complete_or_bundled(command: &str, from_path: Option<PathBuf>) -> Option<PathBuf> {
    from_path.filter(|p| !incomplete_npm_codex(p)).or_else(|| bundled(command))
}

pub(super) fn in_path(command: &str) -> Option<PathBuf> {
    find_in(command, std::env::split_paths(&user_path()), EXTENSIONS)
}

/// Chemin, dans une app, d'un CLI qu'elle installe hors du PATH : l'app ChatGPT embarque Codex.
const BUNDLED: &[(&str, &str)] = &[("codex", "ChatGPT.app/Contents/Resources/codex-cli/bin/codex")];

/// Le CLI qu'une app embarque, dans /Applications ou ~/Applications (macOS).
fn bundled(command: &str) -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let roots = [Some(PathBuf::from("/Applications")), crate::tools::home_dir().map(|h| h.join("Applications"))];
    bundled_in(command, roots.into_iter().flatten())
}

fn bundled_in(command: &str, roots: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    let (_, rel) = BUNDLED.iter().find(|(name, _)| *name == command)?;
    roots.map(|root| root.join(rel)).find(|p| p.is_file())
}

/// Codex installé par npm sans son programme natif (installation ou mise à jour interrompue) :
/// son lanceur `@openai/codex/bin/codex.js` est là mais échoue aussitôt (« spawn … ENOENT »). Le
/// programme natif est dans `vendor/<cible>/bin/` (`vendor/<cible>/codex/` jusqu'à la 0.116), chez le
/// paquet ou chez son paquet de plateforme `@openai/codex-<os>-<arch>`, imbriqué ou à côté.
fn incomplete_npm_codex(path: &Path) -> bool {
    let Ok(real) = path.canonicalize() else { return false };
    let Some(pkg) = real.parent().and_then(Path::parent) else { return false };
    if real.file_name().is_none_or(|n| n != "codex.js") || !pkg.ends_with("@openai/codex") {
        return false;
    }
    let platform_vendors = |dir: PathBuf| {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("codex-"))
            .map(|e| e.path().join("vendor"))
    };
    let mut vendors = std::iter::once(pkg.join("vendor"))
        .chain(platform_vendors(pkg.join("node_modules/@openai")))
        .chain(pkg.parent().map(Path::to_path_buf).into_iter().flat_map(platform_vendors));
    !vendors.any(|vendor| {
        std::fs::read_dir(vendor).into_iter().flatten().flatten().any(|target| {
            let target = target.path();
            ["bin", "codex"].iter().any(|dir| ["codex", "codex.exe"].iter().any(|exe| target.join(dir).join(exe).is_file()))
        })
    })
}

/// Le PATH du terminal de l'utilisateur. Une app lancée du Dock ou du Finder n'a qu'un PATH
/// minimal : on demande le sien au shell de connexion, une fois.
#[cfg(not(windows))]
pub fn user_path() -> String {
    static PATH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PATH.get_or_init(|| shell_path().unwrap_or_else(|| std::env::var("PATH").unwrap_or_default())).clone()
}

/// Le PATH du poste, à jour : celui que Windows donnerait à un programme lancé maintenant. Un
/// programme garde le PATH de son lancement ; sans cela, un CLI installé pendant que Willy tourne
/// (Claude Code, Codex, Node…) resterait introuvable jusqu'à sa relance. Le PATH de Willy est
/// remplacé au passage : les commandes, terminaux et connecteurs lancés ensuite en héritent.
#[cfg(windows)]
pub fn user_path() -> String {
    let current = std::env::var("PATH").unwrap_or_default();
    let Some(fresh) = registry_path() else { return current };
    let merged = merge_paths(&fresh, &current, ';');
    if merged != current {
        // SAFETY : sous Windows, changer l'environnement est sûr même avec d'autres fils
        // (documentation de `std::env::set_var`).
        unsafe { std::env::set_var("PATH", &merged) };
    }
    merged
}

/// Remet à jour le PATH de Willy avant de lancer un programme (voir `user_path`). Ailleurs que
/// sous Windows, rien : le PATH du shell de connexion est passé à chaque lancement.
pub fn refresh_path() {
    #[cfg(windows)]
    user_path();
}

/// Le PATH tel que Windows le compose pour un nouveau programme : celui du système, puis celui
/// de l'utilisateur, avec leurs variables (`%USERPROFILE%`…) remplacées.
#[cfg(windows)]
fn registry_path() -> Option<String> {
    use winreg::{RegKey, enums::*};
    let read = |root, key: &str| RegKey::predef(root).open_subkey(key).and_then(|k| k.get_value::<String, _>("Path")).ok();
    let parts: Vec<String> = [
        read(HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment"),
        read(HKEY_CURRENT_USER, "Environment"),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| expand_vars(&parts.join(";"), |name| std::env::var(name).ok()))
}

/// Remplace les `%NOM%` par leur valeur ; un nom inconnu reste tel quel, comme sous Windows.
#[cfg_attr(not(windows), allow(dead_code))]
fn expand_vars(text: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => {
                let name = &after[..end];
                match lookup(name) {
                    Some(value) => out.push_str(&value),
                    None => out.push_str(&rest[start..start + end + 2]),
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Le PATH à jour (`fresh`) d'abord, puis ce que le PATH actuel avait en plus (ajouté par le
/// programme qui a lancé Willy). Sans doublon ni dossier vide ; les dossiers se comparent sans la
/// casse ni le séparateur final, comme sous Windows.
#[cfg_attr(not(windows), allow(dead_code))]
fn merge_paths(fresh: &str, current: &str, sep: char) -> String {
    let key = |dir: &str| dir.trim_end_matches(['\\', '/']).to_lowercase();
    let mut seen = std::collections::HashSet::new();
    fresh
        .split(sep)
        .chain(current.split(sep))
        .map(str::trim)
        .filter(|dir| !dir.is_empty() && seen.insert(key(dir)))
        .collect::<Vec<_>>()
        .join(&sep.to_string())
}

/// Demande son PATH au shell de l'utilisateur (voir `terminal::RUN_SCRIPT`). Le shell peut
/// écrire autre chose en démarrant : la valeur est prise entre deux marques. None s'il ne
/// répond pas en 5 secondes.
#[cfg(not(windows))]
fn shell_path() -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    const START: &str = "__willy_path_start__";
    const END: &str = "__willy_path_end__";
    let mut child = Command::new(crate::terminal::user_shell())
        .args(crate::terminal::RUN_SCRIPT)
        .arg(format!("printf '{START}%s{END}' \"$PATH\""))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        let _ = tx.send(text);
    });
    let text = rx.recv_timeout(Duration::from_secs(5));
    if text.is_err() {
        let _ = child.kill();
    }
    let _ = child.wait();
    let text = text.ok()?;
    let value = text.split(START).nth(1)?.split(END).next()?;
    (!value.is_empty()).then(|| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    #[test]
    fn expands_windows_variables_and_keeps_unknown_ones() {
        let lookup = |name: &str| (name == "USERPROFILE").then(|| r"C:\Users\andy".to_string());
        assert_eq!(expand_vars(r"%USERPROFILE%\.local\bin;%NOPE%\bin", lookup), r"C:\Users\andy\.local\bin;%NOPE%\bin");
        assert_eq!(expand_vars("100% sûr", lookup), "100% sûr");
        assert_eq!(expand_vars("%%;%", lookup), "%%;%");
    }

    #[test]
    fn fresh_path_comes_first_and_keeps_what_willy_was_given() {
        let fresh = r"C:\Windows;C:\Users\andy\AppData\Roaming\npm;;C:\Users\andy\.local\bin";
        let current = r"C:\WINDOWS\;C:\Tools;C:\Users\andy\AppData\Roaming\npm";
        assert_eq!(
            merge_paths(fresh, current, ';'),
            r"C:\Windows;C:\Users\andy\AppData\Roaming\npm;C:\Users\andy\.local\bin;C:\Tools"
        );
        assert_eq!(merge_paths(current, current, ';'), current, "rien de nouveau : le PATH ne change pas");
    }

    #[test]
    fn finds_programs_in_the_path_with_windows_extensions() {
        let (a, b) = (temp_dir(), temp_dir());
        std::fs::write(b.join("claude"), "").unwrap();
        std::fs::write(b.join("codex.cmd"), "").unwrap();
        std::fs::create_dir(b.join("gemini")).unwrap();
        let dirs = || vec![PathBuf::new(), a.clone(), b.clone()].into_iter();
        let windows = [".exe", ".cmd", ".bat", ""];
        assert_eq!(find_in("claude", dirs(), &[""]), Some(b.join("claude")));
        assert_eq!(find_in("codex", dirs(), &[""]), None, "sans extension, codex.cmd ne compte pas");
        assert_eq!(find_in("codex", dirs(), &windows), Some(b.join("codex.cmd")));
        assert_eq!(find_in("gemini", dirs(), &windows), None, "un dossier n'est pas un programme");
        assert_eq!(find_in("opencode", dirs(), &windows), None);
        // Un chemin est pris tel quel, sans chercher dans le PATH.
        let full = b.join("claude");
        assert_eq!(find_in(full.to_str().unwrap(), std::iter::empty(), &[""]), Some(full));
        for d in [a, b] {
            std::fs::remove_dir_all(d).ok();
        }
    }

    #[test]
    fn an_npm_codex_without_its_native_program_is_incomplete() {
        let root = temp_dir();
        let pkg = root.join("lib/node_modules/@openai/codex");
        std::fs::create_dir_all(pkg.join("bin")).unwrap();
        std::fs::write(pkg.join("bin/codex.js"), "").unwrap();
        let platform = pkg.join("node_modules/@openai/codex-darwin-arm64/vendor/aarch64-apple-darwin");
        std::fs::create_dir_all(platform.join("path")).unwrap();
        std::fs::write(platform.join("path/rg"), "").unwrap();
        #[cfg(unix)]
        let launcher = {
            let link = root.join("codex");
            std::os::unix::fs::symlink(pkg.join("bin/codex.js"), &link).unwrap();
            link
        };
        #[cfg(not(unix))]
        let launcher = pkg.join("bin/codex.js");
        assert!(incomplete_npm_codex(&launcher), "seul rg est là");
        std::fs::create_dir_all(platform.join("bin")).unwrap();
        std::fs::write(platform.join("bin/codex"), "").unwrap();
        assert!(!incomplete_npm_codex(&launcher));
        // Rangement d'avant la 0.117.
        std::fs::remove_dir_all(platform.join("bin")).unwrap();
        std::fs::create_dir_all(platform.join("codex")).unwrap();
        std::fs::write(platform.join("codex/codex"), "").unwrap();
        assert!(!incomplete_npm_codex(&launcher));
        // Paquet de plateforme à côté du paquet, et non dedans.
        std::fs::remove_dir_all(pkg.join("node_modules")).unwrap();
        assert!(incomplete_npm_codex(&launcher));
        let beside = root.join("lib/node_modules/@openai/codex-darwin-arm64/vendor/aarch64-apple-darwin/codex");
        std::fs::create_dir_all(&beside).unwrap();
        std::fs::write(beside.join("codex"), "").unwrap();
        assert!(!incomplete_npm_codex(&launcher));
        // Un autre programme n'est jamais concerné.
        std::fs::write(root.join("claude"), "").unwrap();
        assert!(!incomplete_npm_codex(&root.join("claude")));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn codex_can_come_from_the_chatgpt_app() {
        let (empty, apps) = (temp_dir(), temp_dir());
        let inside = apps.join("ChatGPT.app/Contents/Resources/codex-cli/bin");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::write(inside.join("codex"), "").unwrap();
        let roots = || vec![empty.clone(), apps.clone()].into_iter();
        assert_eq!(bundled_in("codex", roots()), Some(inside.join("codex")));
        assert_eq!(bundled_in("claude", roots()), None);
        assert_eq!(bundled_in("codex", std::iter::once(empty.clone())), None);
        for d in [empty, apps] {
            std::fs::remove_dir_all(d).ok();
        }
    }
}
