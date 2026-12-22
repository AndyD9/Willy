//! Sessions isolées : un worktree git par session, sur sa propre branche, et la
//! vue des modifications d'une session par rapport à son point de départ.

use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

fn run_git(dir: &Path, args: &[&str]) -> Result<std::process::Output> {
    run_git_env(dir, args, &[])
}

fn run_git_env(dir: &Path, args: &[&str], env: &[(&str, &std::ffi::OsStr)]) -> Result<std::process::Output> {
    let mut cmd = Command::new("git");
    cmd.envs(env.iter().copied());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Git installé pendant que Willy tourne : trouvé sans relance.
        crate::agents::refresh_path();
        cmd.creation_flags(crate::tools::CREATE_NO_WINDOW);
    }
    // Ce que la configuration du dépôt ferait lancer pour une simple lecture. Un diff passé par un
    // autre programme ne se lirait d'ailleurs pas.
    cmd.arg("-C").arg(dir).args(["-c", "core.fsmonitor=false"]);
    match args.split_first() {
        Some((&"diff", rest)) => cmd.args(["diff", "--no-ext-diff"]).args(rest),
        _ => cmd.args(args),
    };
    cmd
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .context("impossible de lancer git")
}

pub fn git(dir: &Path, args: &[&str]) -> Result<String> {
    git_env(dir, args, &[])
}

/// `git` avec des variables d'environnement en plus (un index à part, par exemple).
pub fn git_env(dir: &Path, args: &[&str], env: &[(&str, &std::ffi::OsStr)]) -> Result<String> {
    let out = run_git_env(dir, args, env)?;
    if !out.status.success() {
        bail!("git {} : {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Diff unifié entre deux fichiers hors de tout dépôt (`None` : le fichier n'existe pas), présenté
/// comme celui de `name`. Vide s'ils sont identiques.
pub fn diff_files(name: &str, old: Option<&Path>, new: Option<&Path>) -> Result<String> {
    let null = Path::new("/dev/null");
    let (a, b) = (utf8(old.unwrap_or(null))?, utf8(new.unwrap_or(null))?);
    // `git diff --no-index` sort avec le code 1 quand il y a des différences : c'est normal.
    let out = run_git(&std::env::temp_dir(), &["diff", "--no-index", "--no-color", "--", a, b])?;
    let text = String::from_utf8_lossy(&out.stdout);
    // Les en-têtes portent les chemins des fichiers comparés : on y remet le nom du fichier.
    let mut lines = text.lines().skip_while(|l| !l.starts_with("@@") && !l.starts_with("Binary")).peekable();
    if lines.peek().is_none() {
        return Ok(String::new());
    }
    Ok(format!("diff --git a/{name} b/{name}\n{}\n", lines.collect::<Vec<_>>().join("\n")))
}

/// Sortie brute d'une commande git (le contenu d'un fichier, par exemple).
pub fn git_raw(dir: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let out = run_git(dir, args)?;
    if !out.status.success() {
        bail!("git {} : {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(out.stdout)
}

pub fn is_repo(dir: &Path) -> bool {
    run_git(dir, &["rev-parse", "--is-inside-work-tree"]).map(|o| o.status.success()).unwrap_or(false)
}

fn slug(s: &str) -> String {
    let s: String = s
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-")
}

pub struct Created {
    pub path: PathBuf,
    pub branch: String,
    pub base: String,
}

/// Crée un worktree pour une session, sur une nouvelle branche partant de HEAD.
pub fn create(repo: &Path, data_dir: &Path, project_name: &str, session_id: &str) -> Result<Created> {
    let base = git(repo, &["rev-parse", "HEAD"])
        .map_err(|_| anyhow::anyhow!("le dépôt n'a encore aucun commit : fais un premier commit avant d'isoler une session"))?
        .trim()
        .to_string();
    let short = &session_id[..8];
    let branch = format!("willy/{short}");
    let path = data_dir.join("worktrees").join(format!("{}-{short}", slug(project_name)));
    std::fs::create_dir_all(data_dir.join("worktrees"))?;
    git(repo, &["worktree", "add", "-b", &branch, utf8(&path)?, &base])?;
    Ok(Created { path, branch, base })
}

/// Chemin passé à git : une erreur plutôt qu'une panique (qui fermerait l'app) s'il n'est pas en UTF-8.
fn utf8(path: &Path) -> Result<&str> {
    path.to_str().with_context(|| format!("chemin illisible pour git : {}", path.display()))
}

/// Supprime le worktree. La branche est conservée : le travail commité n'est pas perdu.
pub fn remove(repo: &Path, path: &Path) -> Result<()> {
    if git(repo, &["worktree", "remove", "--force", utf8(path)?]).is_err() {
        let _ = std::fs::remove_dir_all(path);
        let _ = git(repo, &["worktree", "prune"]);
    }
    Ok(())
}

/// Dossiers qu'une commande refait : ignorés par git, ils ne retiennent pas une copie.
const REBUILT: [&str; 5] = ["node_modules", "target", "dist", ".venv", "__pycache__"];

/// Ce que git laisse dans son dossier quand une opération n'est pas finie.
const UNFINISHED: [&str; 8] =
    ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "BISECT_LOG", "rebase-merge", "rebase-apply", "sequencer", "index.lock"];

/// Supprime le worktree s'il n'a rien à perdre ; la branche est conservée. Faux : il est gardé. Une
/// erreur de git aussi veut dire qu'il est encore là.
pub fn remove_if_spare(repo: &Path, path: &Path) -> Result<bool> {
    if !path.try_exists()? {
        return Ok(true);
    }
    if !is_spare(path)? {
        return Ok(false);
    }
    // Sans `--force` : git revérifie, et refuse une copie modifiée entre-temps ou verrouillée.
    git(repo, &["worktree", "remove", utf8(path)?])?;
    Ok(true)
}

/// Tout ce que contient ce worktree est commité sur une branche, ou se refait.
fn is_spare(path: &Path) -> Result<bool> {
    // Un worktree abîmé répondrait pour le dépôt qui contient son dossier.
    let top = git(path, &["rev-parse", "--show-toplevel"])?;
    if Path::new(top.trim_end_matches(['\r', '\n'])).canonicalize()? != path.canonicalize()? {
        return Ok(false);
    }
    // Hors d'une branche, ses commits partiraient avec lui.
    git(path, &["symbolic-ref", "-q", "HEAD"])?;
    let git_dir = git(path, &["rev-parse", "--absolute-git-dir"])?;
    let git_dir = Path::new(git_dir.trim_end_matches(['\r', '\n']));
    for name in UNFINISHED {
        if git_dir.join(name).try_exists()? {
            return Ok(false);
        }
    }
    // Les fichiers que l'on a dit à git de ne plus regarder : `status` tairait leurs modifications.
    if git(path, &["ls-files", "-v"])?.lines().any(|l| l.starts_with(|c: char| c == 'S' || c.is_ascii_lowercase())) {
        return Ok(false);
    }
    let status = git(
        path,
        &["status", "--porcelain", "-z", "--untracked-files=all", "--ignored=matching", "--ignore-submodules=none"],
    )?;
    Ok(status.split_terminator('\0').all(|entry| entry.strip_prefix("!! ").is_some_and(is_rebuilt)))
}

/// Ce chemin ignoré est un dossier connu (git finit un dossier par `/`), ou se trouve dedans.
fn is_rebuilt(ignored: &str) -> bool {
    ignored.rsplit_once('/').is_some_and(|(folders, _)| folders.split('/').any(|f| REBUILT.contains(&f)))
}

/// Commite tout le travail en cours du dossier, fichiers nouveaux compris, s'il y en a.
pub fn commit_all(dir: &Path, message: &str) -> Result<()> {
    git(dir, &["add", "-A"])?;
    if !git(dir, &["status", "--porcelain"])?.trim().is_empty() {
        git(dir, &["commit", "-q", "-m", message])?;
    }
    Ok(())
}

/// Fusionne `branch` dans la branche courante de `repo`, par un commit de fusion. Renvoie le nom
/// de la branche courante. En cas de conflit la fusion est annulée : le dépôt reste comme il était.
pub fn merge(repo: &Path, branch: &str, message: &str) -> Result<String> {
    let into = git(repo, &["rev-parse", "--abbrev-ref", "HEAD"])?.trim().to_string();
    if git(repo, &["rev-list", "--count", &format!("HEAD..{branch}")])?.trim() == "0" {
        bail!("La branche {branch} n'apporte rien : il n'y a rien à fusionner.");
    }
    let out = run_git(repo, &["merge", "--no-ff", "-m", message, branch])?;
    if out.status.success() {
        return Ok(into);
    }
    // Une fusion commencée (conflit) est annulée ; sinon git a refusé avant de toucher au dépôt.
    if run_git(repo, &["rev-parse", "-q", "--verify", "MERGE_HEAD"])?.status.success() {
        git(repo, &["merge", "--abort"])?;
        bail!(
            "Conflit entre {branch} et {into} : la fusion est annulée, rien n'a changé. Pour la faire à la main, dans le dossier du projet : git merge {branch}"
        );
    }
    bail!("git a refusé de fusionner {branch} dans {into} : {}", String::from_utf8_lossy(&out.stderr).trim());
}

#[derive(Serialize)]
pub struct FileChange {
    pub path: String,
    /// "A" ajouté, "M" modifié, "D" supprimé, "R" renommé, "?" non suivi
    pub status: String,
    pub added: i64,
    pub removed: i64,
}

#[derive(Serialize)]
pub struct Changes {
    pub branch: String,
    pub base: String,
    pub commits: i64,
    pub files: Vec<FileChange>,
}

/// Modifications du dossier par rapport à `base` (commits + travail non commité + fichiers nouveaux).
pub fn changes(dir: &Path, base: &str) -> Result<Changes> {
    let branch = git(dir, &["rev-parse", "--abbrev-ref", "HEAD"])?.trim().to_string();
    let commits = git(dir, &["rev-list", "--count", &format!("{base}..HEAD")])
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    // `-z` : les noms tels quels, accents et tabulations compris. `--relative` : depuis ce dossier, même
    // s'il n'est qu'une partie du dépôt, comme le fait `ls-files`.
    let mut counts = HashMap::new();
    let numstat = git(dir, &["diff", "--relative", "--numstat", "-M", "-z", base])?;
    let mut parts = numstat.split('\0');
    while let Some(line) = parts.next().filter(|l| !l.is_empty()) {
        let mut fields = line.splitn(3, '\t');
        let mut count = || fields.next().and_then(|n| n.parse::<i64>().ok()).unwrap_or(0);
        let (added, removed) = (count(), count());
        // Un fichier renommé : pas de nom sur cette ligne, l'ancien et le nouveau suivent.
        let path = match fields.next().filter(|p| !p.is_empty()) {
            Some(path) => path,
            None => {
                parts.next();
                parts.next().unwrap_or_default()
            }
        };
        counts.insert(path, (added, removed));
    }
    let mut files: Vec<FileChange> = Vec::new();
    let names = git(dir, &["diff", "--relative", "--name-status", "-M", "-z", base])?;
    let mut parts = names.split('\0');
    while let Some(status) = parts.next().and_then(|s| s.chars().next()) {
        // Renommé ou copié : l'ancien nom d'abord.
        if matches!(status, 'R' | 'C') {
            parts.next();
        }
        let path = parts.next().unwrap_or_default();
        let (added, removed) = counts.get(path).copied().unwrap_or_default();
        files.push(FileChange { path: path.to_string(), status: status.to_string(), added, removed });
    }
    for path in untracked(dir)?.split_terminator('\0') {
        let lines = std::fs::read_to_string(dir.join(path)).map(|t| t.lines().count() as i64).unwrap_or(0);
        files.push(FileChange { path: path.to_string(), status: "?".into(), added: lines, removed: 0 });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Changes { branch, base: base.chars().take(8).collect(), commits, files })
}

/// Les fichiers que git ne suit pas encore, séparés par des zéros.
fn untracked(dir: &Path) -> Result<String> {
    git(dir, &["ls-files", "--others", "--exclude-standard", "-z"])
}

/// Diff unifié par rapport à `base`, fichiers non suivis compris.
pub fn diff(dir: &Path, base: &str) -> Result<String> {
    // Les noms des en-têtes sont lus par l'interface : écrits tels quels, pas en codes.
    const PLAIN: [&str; 2] = ["-c", "core.quotepath=false"];
    let mut out = git(dir, &[&PLAIN[..], &["diff", "--no-ext-diff", "--relative", "-M", base]].concat())?;
    for path in untracked(dir)?.split_terminator('\0') {
        // `git diff --no-index` sort avec le code 1 quand il y a des différences : c'est normal.
        let o = run_git(dir, &[&PLAIN[..], &["diff", "--no-ext-diff", "--no-index", "--", "/dev/null", path]].concat())?;
        out.push_str(&String::from_utf8_lossy(&o.stdout));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_name_files_as_they_are_from_the_folder_of_the_session() {
        let repo = crate::testing::temp_dir();
        let dir = repo.join("partie");
        std::fs::create_dir_all(dir.join("sous")).unwrap();
        let run = |args: &[&str]| git(&repo, args).unwrap();
        run(&["init", "-q", "-b", "main"]);
        run(&["config", "user.email", "test@example.com"]);
        run(&["config", "user.name", "Test"]);
        let ten = "ligne\n".repeat(10);
        for (path, text) in [("a.txt", "un\n"), ("sous/a.txt", "un\n"), ("été.txt", "un\n"), ("vieux.txt", ten.as_str())] {
            std::fs::write(dir.join(path), text).unwrap();
        }
        std::fs::write(repo.join("ailleurs.txt"), "un\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "init"]);
        std::fs::write(dir.join("sous/a.txt"), "un\ndeux\ntrois\n").unwrap();
        std::fs::write(dir.join("été.txt"), "un\ndeux\n").unwrap();
        std::fs::write(dir.join("clé neuve.txt"), "neuf\n").unwrap();
        std::fs::write(repo.join("ailleurs.txt"), "deux\n").unwrap();
        run(&["mv", "partie/vieux.txt", "partie/neuf.txt"]);
        std::fs::write(dir.join("neuf.txt"), format!("{ten}de plus\n")).unwrap();

        let files = changes(&dir, "HEAD").unwrap().files;
        let seen: Vec<_> = files.iter().map(|f| (f.path.as_str(), f.status.as_str(), f.added, f.removed)).collect();
        assert_eq!(seen, [("clé neuve.txt", "?", 1, 0), ("neuf.txt", "R", 1, 0), ("sous/a.txt", "M", 2, 0), ("été.txt", "M", 1, 0)]);
        let text = diff(&dir, "HEAD").unwrap();
        assert!(text.contains("+++ b/été.txt") && text.contains("+++ b/clé neuve.txt") && text.contains("+neuf"), "{text}");
        assert!(!text.contains("ailleurs") && !text.contains("partie/"), "{text}");
        std::fs::remove_dir_all(&repo).ok();
    }

    /// Un dépôt d'un commit, qui ignore `node_modules` et `.env`, et la copie d'une session.
    fn isolated() -> (PathBuf, PathBuf, Created) {
        let tmp = crate::testing::temp_dir();
        let repo = tmp.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::write(repo.join("a.txt"), "un\n").unwrap();
        std::fs::write(repo.join(".gitignore"), "node_modules\n.env\n").unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["config", "user.email", "test@example.com"],
            &["config", "user.name", "Test"],
            &["add", "."],
            &["commit", "-q", "-m", "init"],
        ] {
            git(&repo, args).unwrap();
        }
        let copy = create(&repo, &tmp, "Repo", "0123456789abcdef").unwrap();
        (tmp, repo, copy)
    }

    #[test]
    fn a_copy_with_nothing_to_lose_is_removed_and_its_branch_stays() {
        let (tmp, repo, copy) = isolated();
        std::fs::write(copy.path.join("a.txt"), "deux\n").unwrap();
        commit_all(&copy.path, "travail").unwrap();
        std::fs::create_dir_all(copy.path.join("web/node_modules/pkg")).unwrap();
        std::fs::write(copy.path.join("web/node_modules/pkg/i.js"), "1\n").unwrap();
        assert!(remove_if_spare(&repo, &copy.path).unwrap());
        assert!(!copy.path.exists());
        assert_eq!(git(&repo, &["show", &format!("{}:a.txt", copy.branch)]).unwrap(), "deux\n");
        assert!(remove_if_spare(&repo, &copy.path).unwrap(), "déjà partie : rien à garder");
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn a_copy_with_something_to_lose_is_kept() {
        type Spoil = fn(&Path);
        let cases: [(&str, Spoil); 7] = [
            ("fichier modifié", |p| std::fs::write(p.join("a.txt"), "deux\n").unwrap()),
            ("fichier non suivi", |p| std::fs::write(p.join("b.txt"), "neuf\n").unwrap()),
            ("fichier ignoré inconnu", |p| std::fs::write(p.join(".env"), "CLE=1\n").unwrap()),
            ("fichier au nom d'un dossier connu", |p| std::fs::write(p.join("node_modules"), "notes\n").unwrap()),
            ("modification cachée à git", |p| {
                git(p, &["update-index", "--assume-unchanged", "a.txt"]).unwrap();
                std::fs::write(p.join("a.txt"), "deux\n").unwrap();
            }),
            ("opération git en cours", |p| {
                let dir = git(p, &["rev-parse", "--absolute-git-dir"]).unwrap();
                std::fs::write(Path::new(dir.trim()).join("MERGE_HEAD"), git(p, &["rev-parse", "HEAD"]).unwrap()).unwrap();
            }),
            ("commit hors d'une branche", |p| {
                git(p, &["checkout", "-q", "--detach"]).unwrap();
                git(p, &["commit", "-q", "--allow-empty", "-m", "perdu"]).unwrap();
            }),
        ];
        for (what, spoil) in cases {
            let (tmp, repo, copy) = isolated();
            spoil(&copy.path);
            assert!(!remove_if_spare(&repo, &copy.path).unwrap_or(false), "{what}");
            assert!(copy.path.join(".gitignore").exists(), "{what}");
            std::fs::remove_dir_all(&tmp).ok();
        }
    }

    #[test]
    fn a_copy_git_cannot_read_is_kept() {
        let (tmp, repo, copy) = isolated();
        std::fs::remove_dir_all(&repo).unwrap();
        assert!(remove_if_spare(&repo, &copy.path).is_err());
        assert!(copy.path.join("a.txt").exists());
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn worktree_lifecycle_and_changes() {
        let tmp = crate::testing::temp_dir();
        let repo = tmp.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]).unwrap();
        git(&repo, &["config", "user.email", "test@example.com"]).unwrap();
        git(&repo, &["config", "user.name", "Test"]).unwrap();
        assert!(create(&repo, &tmp, "Repo", "0123456789abcdef").is_err(), "pas de commit : refus");
        std::fs::write(repo.join("a.txt"), "un\ndeux\n").unwrap();
        git(&repo, &["add", "."]).unwrap();
        git(&repo, &["commit", "-q", "-m", "init"]).unwrap();

        let wt = create(&repo, &tmp, "Mon Repo", "0123456789abcdef").unwrap();
        assert_eq!(wt.branch, "willy/01234567");
        assert!(wt.path.join("a.txt").exists());
        std::fs::write(wt.path.join("a.txt"), "un\ndeux\ntrois\n").unwrap();
        std::fs::write(wt.path.join("b.txt"), "nouveau\n").unwrap();

        let c = changes(&wt.path, &wt.base).unwrap();
        assert_eq!(c.branch, "willy/01234567");
        let summary: Vec<(String, String, i64)> = c.files.iter().map(|f| (f.path.clone(), f.status.clone(), f.added)).collect();
        assert_eq!(summary, vec![("a.txt".into(), "M".into(), 1), ("b.txt".into(), "?".into(), 1)]);
        let d = diff(&wt.path, &wt.base).unwrap();
        assert!(d.contains("+trois") && d.contains("+nouveau"));
        // Le dépôt principal n'est pas touché.
        assert_eq!(std::fs::read_to_string(repo.join("a.txt")).unwrap(), "un\ndeux\n");

        remove(&repo, &wt.path).unwrap();
        assert!(!wt.path.exists());
        assert!(git(&repo, &["branch", "--list", "willy/01234567"]).unwrap().contains("willy/01234567"), "branche conservée");
        std::fs::remove_dir_all(&tmp).ok();
    }
}
