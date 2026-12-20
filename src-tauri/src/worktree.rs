//! Sessions isolées : un worktree git par session, sur sa propre branche, et la
//! vue des modifications d'une session par rapport à son point de départ.

use anyhow::{bail, Context, Result};
use serde::Serialize;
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
    let mut files: Vec<FileChange> = Vec::new();
    for line in git(dir, &["diff", "--name-status", "-M", base])?.lines() {
        let mut parts = line.split('\t');
        let st = parts.next().unwrap_or("");
        let path = parts.next_back().unwrap_or("").to_string();
        if !path.is_empty() {
            files.push(FileChange { path, status: st.chars().next().unwrap_or('M').to_string(), added: 0, removed: 0 });
        }
    }
    for line in git(dir, &["diff", "--numstat", "-M", base])?.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() >= 3 {
            let path = parts[parts.len() - 1];
            if let Some(f) = files.iter_mut().find(|f| f.path == path || path.ends_with(&f.path)) {
                f.added = parts[0].parse().unwrap_or(0);
                f.removed = parts[1].parse().unwrap_or(0);
            }
        }
    }
    for path in git(dir, &["ls-files", "--others", "--exclude-standard"])?.lines() {
        let lines = std::fs::read_to_string(dir.join(path)).map(|t| t.lines().count() as i64).unwrap_or(0);
        files.push(FileChange { path: path.to_string(), status: "?".into(), added: lines, removed: 0 });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Changes { branch, base: base.chars().take(8).collect(), commits, files })
}

/// Diff unifié par rapport à `base`, fichiers non suivis compris.
pub fn diff(dir: &Path, base: &str) -> Result<String> {
    let mut out = git(dir, &["diff", "-M", base])?;
    for path in git(dir, &["ls-files", "--others", "--exclude-standard"])?.lines() {
        // `git diff --no-index` sort avec le code 1 quand il y a des différences : c'est normal.
        let o = run_git(dir, &["diff", "--no-index", "--", "/dev/null", path])?;
        out.push_str(&String::from_utf8_lossy(&o.stdout));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worktree_lifecycle_and_changes() {
        let tmp = std::env::temp_dir().join(format!("willy-wt-{}", uuid::Uuid::new_v4()));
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
