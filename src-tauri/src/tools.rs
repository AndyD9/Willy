//! Outils mis à disposition de l'agent.

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// Ce qu'un outil peut faire, pour décider s'il faut demander l'autorisation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Edit,
    Exec,
}

pub fn access(name: &str) -> Access {
    match name {
        "write_file" | "edit_file" => Access::Edit,
        "bash" => Access::Exec,
        _ => Access::Read,
    }
}

fn spec(name: &str, description: &str, parameters: Value) -> Value {
    json!({ "type": "function", "function": { "name": name, "description": description, "parameters": parameters } })
}

/// Outils de lecture seule, pour les sous-agents de recherche.
pub fn read_only_specs() -> Vec<Value> {
    specs(false).into_iter().filter(|s| access(s["function"]["name"].as_str().unwrap_or("")) == Access::Read).collect()
}

/// Définition des outils. Les sous-agents n'ont ni `task` ni `todo_write`.
pub fn specs(main_agent: bool) -> Vec<Value> {
    let mut v = vec![
        spec(
            "read_file",
            "Read a file (text, PDF or DOCX). Returns numbered lines. Use offset/limit for long files.",
            json!({"type": "object", "properties": {
                "path": {"type": "string", "description": "File path, relative to the project folder"},
                "offset": {"type": "integer", "description": "First line to read (1-based)"},
                "limit": {"type": "integer", "description": "Number of lines to read (default 500)"}
            }, "required": ["path"]}),
        ),
        spec(
            "list_dir",
            "List the files and folders in a directory.",
            json!({"type": "object", "properties": {
                "path": {"type": "string", "description": "Directory path, default is the project folder"}
            }}),
        ),
        spec(
            "find_files",
            "Find files by glob pattern, e.g. '**/*.rs' or 'src/**/test_*.py'. Respects .gitignore.",
            json!({"type": "object", "properties": {
                "pattern": {"type": "string"}
            }, "required": ["pattern"]}),
        ),
        spec(
            "grep",
            "Search file contents with a regular expression (case-insensitive when the pattern is all lowercase). Returns path:line: text.",
            json!({"type": "object", "properties": {
                "pattern": {"type": "string", "description": "Regular expression"},
                "path": {"type": "string", "description": "File or folder to search, default is the project folder"},
                "glob": {"type": "string", "description": "Only search files matching this glob, e.g. '*.ts'"}
            }, "required": ["pattern"]}),
        ),
        spec(
            "write_file",
            "Create or overwrite a file with the given content.",
            json!({"type": "object", "properties": {
                "path": {"type": "string"},
                "content": {"type": "string"}
            }, "required": ["path", "content"]}),
        ),
        spec(
            "edit_file",
            "Replace a piece of text in a file. old_string must match once (indentation differences are tolerated) unless replace_all is true. Read the file first.",
            json!({"type": "object", "properties": {
                "path": {"type": "string"},
                "old_string": {"type": "string"},
                "new_string": {"type": "string"},
                "replace_all": {"type": "boolean"}
            }, "required": ["path", "old_string", "new_string"]}),
        ),
        spec(
            "bash",
            "Run a shell command in the project folder and return its output.",
            json!({"type": "object", "properties": {
                "command": {"type": "string"},
                "timeout_secs": {"type": "integer", "description": "Default 120, max 600"}
            }, "required": ["command"]}),
        ),
    ];
    v.push(spec(
        "search_docs",
        "Search the project's document index (all text files, PDF and DOCX in the project and in the folders the user added as sources). Use it for questions about documentation, notes, specs or any content you do not know the location of. Returns the best matching excerpts with their file path; read_file the file for more context.",
        json!({"type": "object", "properties": {
            "query": {"type": "string", "description": "What you are looking for, in words likely to appear in the documents"},
            "limit": {"type": "integer", "description": "Number of excerpts, default 6"}
        }, "required": ["query"]}),
    ));
    if main_agent {
        v.push(spec(
            "todo_write",
            "Write the plan for the current task as a todo list. Send the whole list each time. Keep exactly one item in_progress. Each step should be a concrete, self-contained piece of work. A plan of 4 steps or more is executed by Willy: one sub-agent per step.",
            json!({"type": "object", "properties": {
                "todos": {"type": "array", "items": {"type": "object", "properties": {
                    "content": {"type": "string"},
                    "status": {"type": "string", "enum": ["pending", "in_progress", "completed"]},
                    "independent": {"type": "boolean", "description": "true if this step does not depend on the previous one and can run at the same time"}
                }, "required": ["content", "status"]}}
            }, "required": ["todos"]}),
        ));
        v.push(spec(
            "task",
            "Delegate a self-contained sub-task (research, exploring the code, a focused change) to a sub-agent. It starts with no memory of this conversation and returns only its final report. Give it a complete, precise prompt.",
            json!({"type": "object", "properties": {
                "description": {"type": "string", "description": "Short title, 3-6 words"},
                "prompt": {"type": "string", "description": "Full instructions for the sub-agent"},
                "mode": {"type": "string", "enum": ["research", "edit"], "description": "research: read and search tools only (faster, safe). edit: can also write files and run commands. Default edit."}
            }, "required": ["description", "prompt"]}),
        ));
    }
    v
}

// ---------------- utilitaires ----------------

fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

pub fn resolve(root: &Path, p: &str) -> PathBuf {
    let p = p.trim();
    let pb = if let Some(rest) = p.strip_prefix("~/") {
        home_dir().map(|h| h.join(rest)).unwrap_or_else(|| PathBuf::from(p))
    } else {
        PathBuf::from(p)
    };
    let joined = if pb.is_absolute() { pb } else { root.join(pb) };
    normalize(&joined)
}

fn ensure_inside(root: &Path, p: &Path) -> Result<()> {
    if !p.starts_with(normalize(root)) {
        bail!("refus d'écrire hors du dossier du projet : {}", p.display());
    }
    Ok(())
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).to_string_lossy().to_string()
}

fn floor_boundary(s: &str, mut i: usize) -> usize {
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Coupe un texte trop long en gardant le début et la fin.
pub fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let head = floor_boundary(s, max * 7 / 10);
    let mut tail = s.len() - max * 3 / 10;
    while tail < s.len() && !s.is_char_boundary(tail) {
        tail += 1;
    }
    format!("{}\n… [{} caractères coupés] …\n{}", &s[..head], tail - head, &s[tail..])
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args[key].as_str().ok_or_else(|| anyhow!("argument manquant : {key}"))
}

fn walker(root: &Path) -> ignore::Walk {
    ignore::WalkBuilder::new(root)
        .hidden(false)
        .filter_entry(|e| e.file_name() != ".git")
        .build()
}

/// Texte à montrer dans la demande d'autorisation.
pub fn describe(name: &str, args: &Value) -> (String, String) {
    let path = args["path"].as_str().unwrap_or("?");
    match name {
        "write_file" => {
            let content = args["content"].as_str().unwrap_or("");
            let preview: String = content.lines().take(80).collect::<Vec<_>>().join("\n");
            (format!("Écrire {path}"), preview)
        }
        "edit_file" => {
            let old = args["old_string"].as_str().unwrap_or("");
            let new = args["new_string"].as_str().unwrap_or("");
            let mut d = String::new();
            for l in old.lines() {
                let _ = writeln!(d, "- {l}");
            }
            for l in new.lines() {
                let _ = writeln!(d, "+ {l}");
            }
            (format!("Modifier {path}"), d)
        }
        "bash" => ("Exécuter une commande".into(), args["command"].as_str().unwrap_or("").to_string()),
        other => (other.to_string(), args.to_string()),
    }
}

// ---------------- exécution ----------------

pub async fn execute(name: &str, args: &Value, root: &Path, cancel: &CancellationToken) -> Result<String> {
    match name {
        "read_file" => read_file(args, root).await,
        "list_dir" => list_dir(args, root),
        "find_files" => {
            let pattern = str_arg(args, "pattern")?.to_string();
            let root = root.to_path_buf();
            tokio::task::spawn_blocking(move || find_files(&pattern, &root)).await?
        }
        "grep" => {
            let args = args.clone();
            let root = root.to_path_buf();
            tokio::task::spawn_blocking(move || grep(&args, &root)).await?
        }
        "write_file" => write_file(args, root).await,
        "edit_file" => edit_file(args, root).await,
        "bash" => bash(args, root, cancel).await,
        other => bail!("outil inconnu : {other}"),
    }
}

async fn read_file(args: &Value, root: &Path) -> Result<String> {
    let path = resolve(root, str_arg(args, "path")?);
    if path.is_dir() {
        bail!("{} est un dossier : utilise list_dir", rel(root, &path));
    }
    let text = if crate::index::is_document(&path) {
        let p = path.clone();
        tokio::task::spawn_blocking(move || crate::index::extract_text(&p))
            .await?
            .map_err(|e| anyhow!("impossible de lire {} : {e:#}", rel(root, &path)))?
    } else {
        tokio::fs::read_to_string(&path)
            .await
            .map_err(|e| anyhow!("impossible de lire {} : {e}", rel(root, &path)))?
    };
    let offset = args["offset"].as_u64().unwrap_or(1).max(1) as usize;
    let limit = args["limit"].as_u64().unwrap_or(500).clamp(1, 2000) as usize;
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return Ok("(fichier vide)".into());
    }
    let mut out = String::new();
    for (i, l) in lines.iter().enumerate().skip(offset - 1).take(limit) {
        let l = if l.len() > 500 { &l[..floor_boundary(l, 500)] } else { l };
        let _ = writeln!(out, "{:>5}\t{}", i + 1, l);
    }
    let shown_end = offset - 1 + limit;
    if shown_end < lines.len() {
        let _ = writeln!(out, "… {} lignes de plus (utilise offset pour continuer)", lines.len() - shown_end);
    }
    Ok(out)
}

fn list_dir(args: &Value, root: &Path) -> Result<String> {
    let path = resolve(root, args["path"].as_str().unwrap_or("."));
    let mut entries: Vec<(bool, String)> = std::fs::read_dir(&path)
        .map_err(|e| anyhow!("impossible de lister {} : {e}", path.display()))?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name() != ".git" && e.file_name() != ".DS_Store")
        .map(|e| (e.path().is_dir(), e.file_name().to_string_lossy().to_string()))
        .collect();
    entries.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    let total = entries.len();
    let mut out = String::new();
    for (is_dir, name) in entries.into_iter().take(300) {
        let _ = writeln!(out, "{name}{}", if is_dir { "/" } else { "" });
    }
    if total > 300 {
        let _ = writeln!(out, "… {} entrées de plus", total - 300);
    }
    if out.is_empty() {
        out = "(dossier vide)".into();
    }
    Ok(out)
}

fn find_files(pattern: &str, root: &Path) -> Result<String> {
    let pat = if pattern.contains('/') { pattern.to_string() } else { format!("**/{pattern}") };
    let glob = globset::Glob::new(&pat)?.compile_matcher();
    let mut out = Vec::new();
    for e in walker(root).filter_map(|e| e.ok()) {
        if !e.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let r = rel(root, e.path());
        if glob.is_match(&r) {
            out.push(r);
            if out.len() >= 200 {
                out.push("… (200 résultats max)".into());
                break;
            }
        }
    }
    Ok(if out.is_empty() { "Aucun fichier trouvé.".into() } else { out.join("\n") })
}

fn grep(args: &Value, root: &Path) -> Result<String> {
    // « smart case » comme ripgrep : insensible à la casse si le motif est tout en minuscules.
    let pattern = str_arg(args, "pattern")?;
    let insensitive = !pattern.chars().any(|c| c.is_uppercase());
    let re = regex::RegexBuilder::new(pattern).case_insensitive(insensitive).build()?;
    let base = resolve(root, args["path"].as_str().unwrap_or("."));
    let filter = match args["glob"].as_str() {
        Some(g) if !g.is_empty() => {
            let g = if g.contains('/') { g.to_string() } else { format!("**/{g}") };
            Some(globset::Glob::new(&g)?.compile_matcher())
        }
        _ => None,
    };
    let mut out = Vec::new();
    'files: for e in walker(&base).filter_map(|e| e.ok()) {
        if !e.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let r = rel(root, e.path());
        if let Some(f) = &filter {
            if !f.is_match(&r) {
                continue;
            }
        }
        if e.metadata().map(|m| m.len() > 1_000_000).unwrap_or(true) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
        for (i, line) in text.lines().enumerate() {
            if re.is_match(line) {
                let line = line.trim();
                let line = &line[..floor_boundary(line, 200.min(line.len()))];
                out.push(format!("{r}:{}: {line}", i + 1));
                if out.len() >= 200 {
                    out.push("… (200 résultats max)".into());
                    break 'files;
                }
            }
        }
    }
    Ok(if out.is_empty() { "Aucun résultat.".into() } else { out.join("\n") })
}

async fn write_file(args: &Value, root: &Path) -> Result<String> {
    let path = resolve(root, str_arg(args, "path")?);
    ensure_inside(root, &path)?;
    let content = str_arg(args, "content")?;
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let existed = path.exists();
    tokio::fs::write(&path, content).await?;
    Ok(format!(
        "{} {} ({} lignes)",
        if existed { "Écrasé" } else { "Créé" },
        rel(root, &path),
        content.lines().count()
    ))
}

async fn edit_file(args: &Value, root: &Path) -> Result<String> {
    let path = resolve(root, str_arg(args, "path")?);
    ensure_inside(root, &path)?;
    let old = str_arg(args, "old_string")?;
    let new = str_arg(args, "new_string")?;
    if old.is_empty() {
        bail!("old_string est vide : utilise write_file pour créer un fichier");
    }
    let text = tokio::fs::read_to_string(&path)
        .await
        .map_err(|e| anyhow!("impossible de lire {} : {e}", rel(root, &path)))?;
    let count = text.matches(old).count();
    let replace_all = args["replace_all"].as_bool().unwrap_or(false);
    if count == 0 {
        // Les petits modèles se trompent souvent d'indentation ou d'espaces en fin de ligne.
        return match loose_replace(&text, old, new) {
            Loose::Done(updated) => {
                tokio::fs::write(&path, updated).await?;
                Ok(format!("Modifié {} (texte trouvé en ignorant l'indentation)", rel(root, &path)))
            }
            Loose::Ambiguous(n) => bail!(
                "old_string introuvable tel quel, et {n} passages correspondent en ignorant l'indentation : ajoute du contexte pour le rendre unique"
            ),
            Loose::NotFound => bail!(
                "old_string introuvable dans {}. Lignes les plus proches :\n{}\nRelis ces lignes avec read_file et copie le texte exact.",
                rel(root, &path),
                closest_lines(&text, old)
            ),
        };
    }
    if count > 1 && !replace_all {
        bail!("old_string apparaît {count} fois : ajoute du contexte pour le rendre unique, ou mets replace_all à true");
    }
    let updated = if replace_all { text.replace(old, new) } else { text.replacen(old, new, 1) };
    tokio::fs::write(&path, updated).await?;
    Ok(format!("Modifié {} ({} remplacement{})", rel(root, &path), count, if count > 1 { "s" } else { "" }))
}

/// Dossier personnel : HOME, ou USERPROFILE sous Windows.
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)
}

/// Bash de Git for Windows, s'il est installé.
#[cfg(windows)]
fn git_bash() -> Option<PathBuf> {
    ["ProgramFiles", "ProgramW6432", "LocalAppData"]
        .iter()
        .filter_map(|k| std::env::var_os(k))
        .flat_map(|d| [PathBuf::from(&d).join("Git/bin/bash.exe"), PathBuf::from(&d).join("Programs/Git/bin/bash.exe")])
        .find(|p| p.is_file())
}

/// Le shell qui exécute l'outil `bash`, nommé pour le prompt système.
pub fn shell_name() -> String {
    #[cfg(windows)]
    {
        if git_bash().is_some() { "bash (Git for Windows)".into() } else { "PowerShell".into() }
    }
    #[cfg(not(windows))]
    {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        shell.rsplit('/').next().unwrap_or("sh").to_string()
    }
}

/// Commande qui exécute `command` dans un shell : $SHELL -c sur macOS et Linux ; sous Windows,
/// le bash de Git s'il est là (les modèles écrivent surtout du bash), sinon PowerShell, sans
/// ouvrir de fenêtre de console.
pub fn shell_command(command: &str) -> tokio::process::Command {
    #[cfg(windows)]
    {
        let mut c = match git_bash() {
            Some(bash) => {
                let mut c = tokio::process::Command::new(bash);
                c.arg("-c").arg(command);
                c
            }
            None => {
                let mut c = tokio::process::Command::new("powershell.exe");
                c.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
                    .arg(format!("[Console]::OutputEncoding = [Text.Encoding]::UTF8; {command}"));
                c
            }
        };
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        c
    }
    #[cfg(not(windows))]
    {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        let mut c = tokio::process::Command::new(shell);
        c.arg("-c").arg(command);
        c
    }
}

async fn bash(args: &Value, root: &Path, cancel: &CancellationToken) -> Result<String> {
    let command = str_arg(args, "command")?;
    let secs = args["timeout_secs"].as_u64().unwrap_or(120).clamp(1, 600);
    let child = shell_command(command)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let output = tokio::select! {
        _ = cancel.cancelled() => bail!("interrompu"),
        _ = tokio::time::sleep(Duration::from_secs(secs)) => bail!("délai de {secs} s dépassé, commande arrêtée"),
        o = child.wait_with_output() => o?,
    };
    let mut out = String::from_utf8_lossy(&output.stdout).to_string();
    let err = String::from_utf8_lossy(&output.stderr);
    if !err.trim().is_empty() {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&err);
    }
    let code = output.status.code().map(|c| c.to_string()).unwrap_or_else(|| "signal".into());
    if out.trim().is_empty() {
        out = "(aucune sortie)".into();
    }
    Ok(format!("{}\n[code de sortie : {code}]", clip(out.trim_end(), 10_000)))
}

/// Contenu des fichiers et dossiers joints par l'utilisateur.
pub async fn attachment_context(root: &Path, paths: &[String]) -> Option<String> {
    if paths.is_empty() {
        return None;
    }
    let mut out = String::new();
    for p in paths {
        let path = resolve(root, p);
        let label = rel(root, &path);
        if path.is_dir() {
            let root2 = root.to_path_buf();
            let listing = tokio::task::spawn_blocking(move || {
                let mut v = Vec::new();
                for e in walker(&path).filter_map(|e| e.ok()).skip(1).take(400) {
                    let mut r = rel(&root2, e.path());
                    if e.file_type().is_some_and(|t| t.is_dir()) {
                        r.push('/');
                    }
                    v.push(r);
                }
                v.join("\n")
            })
            .await
            .unwrap_or_default();
            let _ = writeln!(out, "<folder path=\"{label}\">\n{listing}\n</folder>");
        } else {
            let p = path.clone();
            let read = tokio::task::spawn_blocking(move || crate::index::extract_text(&p))
                .await
                .unwrap_or_else(|e| Err(anyhow!("{e}")));
            match read {
                Ok(t) => {
                    let _ = writeln!(out, "<file path=\"{label}\">\n{}\n</file>", clip(&t, 24_000));
                }
                Err(e) => {
                    let _ = writeln!(out, "<file path=\"{label}\" error=\"{e}\" />");
                }
            }
        }
    }
    Some(format!("Fichiers joints par l'utilisateur :\n{out}"))
}

/// Recherche floue pour l'autocomplétion `@` du champ de saisie.
pub fn search_paths(root: &Path, query: &str) -> Vec<String> {
    let q = query.to_lowercase();
    let mut scored: Vec<(i64, String)> = Vec::new();
    for e in walker(root).filter_map(|e| e.ok()).skip(1).take(40_000) {
        let mut r = rel(root, e.path());
        if e.file_type().is_some_and(|t| t.is_dir()) {
            r.push('/');
        }
        if q.is_empty() {
            if !r.trim_end_matches('/').contains('/') {
                scored.push((0, r));
            }
            continue;
        }
        let lower = r.to_lowercase();
        let score = if let Some(pos) = lower.rfind(&q) {
            // Bonus si la correspondance est dans le nom du fichier.
            let name_start = lower.trim_end_matches('/').rfind('/').map(|i| i + 1).unwrap_or(0);
            let bonus = if pos >= name_start { 500 } else { 0 };
            1000 + bonus - lower.len() as i64
        } else {
            let mut it = lower.chars();
            if q.chars().all(|c| it.any(|x| x == c)) {
                100 - lower.len() as i64
            } else {
                continue;
            }
        };
        scored.push((score, r));
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().take(40).map(|(_, r)| r).collect()
}

// ---------------- tolérance pour les petits modèles ----------------

enum Loose {
    Done(String),
    Ambiguous(usize),
    NotFound,
}

/// Remplacement qui compare les lignes sans leurs espaces de début et de fin.
/// L'indentation du texte de remplacement est recalée sur celle du fichier.
fn loose_replace(text: &str, old: &str, new: &str) -> Loose {
    let want: Vec<&str> = old.lines().map(str::trim).collect();
    let first = want.iter().position(|l| !l.is_empty());
    let last = want.iter().rposition(|l| !l.is_empty());
    let (Some(a), Some(b)) = (first, last) else { return Loose::NotFound };
    let want = &want[a..=b];
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let matches: Vec<usize> = (0..lines.len().saturating_sub(want.len() - 1))
        .filter(|&i| want.iter().enumerate().all(|(k, w)| lines[i + k].trim() == *w))
        .collect();
    match matches.len() {
        0 => return Loose::NotFound,
        1 => {}
        n => return Loose::Ambiguous(n),
    }
    let i = matches[0];
    let indent = |l: &str| l[..l.len() - l.trim_start().len()].to_string();
    // Correspondance indentation du modèle -> indentation du fichier, niveau par niveau.
    let old_lines: Vec<&str> = old.lines().skip(a).take(want.len()).collect();
    let mut map: Vec<(String, String)> = Vec::new();
    for (k, l) in old_lines.iter().enumerate() {
        if l.trim().is_empty() {
            continue;
        }
        let pair = (indent(l), indent(lines[i + k].trim_end_matches(['\n', '\r'])));
        if !map.iter().any(|(m, _)| *m == pair.0) {
            map.push(pair);
        }
    }
    map.sort_by_key(|(m, _)| std::cmp::Reverse(m.len()));
    let ending = if lines[i + want.len() - 1].ends_with('\n') { "\n" } else { "" };
    let mut replacement = String::new();
    let new_lines: Vec<&str> = new.lines().collect();
    for (k, l) in new_lines.iter().enumerate() {
        let fixed = if l.trim().is_empty() {
            l.to_string()
        } else {
            let own = indent(l);
            match map.iter().find(|(m, _)| own.starts_with(m.as_str())) {
                Some((m, f)) => format!("{f}{}", &l[m.len()..]),
                None => l.to_string(),
            }
        };
        replacement.push_str(&fixed);
        if k + 1 < new_lines.len() {
            replacement.push('\n');
        }
    }
    if !new_lines.is_empty() {
        replacement.push_str(ending);
    }
    let mut out = String::with_capacity(text.len() + new.len());
    lines[..i].iter().for_each(|l| out.push_str(l));
    out.push_str(&replacement);
    lines[i + want.len()..].iter().for_each(|l| out.push_str(l));
    Loose::Done(out)
}

/// Similarité de deux lignes (coefficient de Dice sur les bigrammes de caractères).
fn similarity(a: &str, b: &str) -> f64 {
    let grams = |s: &str| -> Vec<(char, char)> {
        let c: Vec<char> = s.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
        c.windows(2).map(|w| (w[0], w[1])).collect()
    };
    let (ga, mut gb) = (grams(a), grams(b));
    if ga.is_empty() || gb.is_empty() {
        return if a.trim() == b.trim() { 1.0 } else { 0.0 };
    }
    let total = ga.len() + gb.len();
    let mut common = 0;
    for g in &ga {
        if let Some(p) = gb.iter().position(|x| x == g) {
            gb.swap_remove(p);
            common += 1;
        }
    }
    2.0 * common as f64 / total as f64
}

/// Les passages du fichier qui ressemblent le plus au début de `old`, avec leurs numéros de ligne.
fn closest_lines(text: &str, old: &str) -> String {
    let Some(probe) = old.lines().map(str::trim).find(|l| !l.is_empty()) else { return String::new() };
    let lines: Vec<&str> = text.lines().collect();
    let mut scored: Vec<(f64, usize)> = lines.iter().enumerate().map(|(i, l)| (similarity(probe, l), i)).collect();
    scored.sort_by(|x, y| y.0.total_cmp(&x.0));
    let mut out = String::new();
    let span = old.lines().count().clamp(1, 6);
    for (score, i) in scored.into_iter().take(2).filter(|(s, _)| *s > 0.3) {
        let _ = writeln!(out, "(ressemblance {:.0} %)", score * 100.0);
        for (k, l) in lines.iter().enumerate().skip(i).take(span) {
            let _ = writeln!(out, "{:>5}\t{}", k + 1, clip(l, 200));
        }
    }
    if out.is_empty() { "(aucune ligne ressemblante)".into() } else { out }
}

/// Lit des arguments JSON tels que les petits modèles les écrivent : bloc de code autour,
/// guillemets simples, virgules en trop, retours à la ligne non échappés, True/False/None,
/// accolades non fermées.
pub fn parse_args(raw: &str) -> Result<Value> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(json!({}));
    }
    if let Ok(v) = serde_json::from_str::<Value>(raw) {
        // Certains modèles encodent les arguments deux fois.
        if let Value::String(inner) = &v {
            if let Ok(v2) = serde_json::from_str::<Value>(inner) {
                return Ok(v2);
            }
        }
        return Ok(v);
    }
    let fixed = repair_json(raw);
    serde_json::from_str(&fixed).map_err(|e| anyhow!("arguments JSON invalides ({e}) : {}", clip(raw, 400)))
}

fn repair_json(raw: &str) -> String {
    let mut s = raw.trim();
    if let Some(rest) = s.strip_prefix("```") {
        s = rest.trim_start_matches(|c: char| c.is_alphanumeric()).trim();
        s = s.strip_suffix("```").unwrap_or(s).trim();
    }
    let mut out = String::with_capacity(s.len() + 8);
    let mut quote: Option<char> = None;
    let mut stack: Vec<char> = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            match c {
                '\\' if i + 1 < chars.len() => {
                    // \' n'est pas un échappement JSON valide.
                    if chars[i + 1] == '\'' {
                        out.push('\'');
                    } else {
                        out.push(c);
                        out.push(chars[i + 1]);
                    }
                    i += 2;
                    continue;
                }
                c if c == q => {
                    out.push('"');
                    quote = None;
                }
                '"' => out.push_str("\\\""),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c => out.push(c),
            }
            i += 1;
            continue;
        }
        match c {
            '"' | '\'' => {
                quote = Some(c);
                out.push('"');
            }
            '{' => {
                stack.push('}');
                out.push(c);
            }
            '[' => {
                stack.push(']');
                out.push(c);
            }
            '}' | ']' => {
                // Virgule en trop avant la fermeture.
                let trimmed = out.trim_end().len();
                if out[..trimmed].ends_with(',') {
                    out.truncate(trimmed - 1);
                }
                stack.pop();
                out.push(c);
            }
            _ => {
                let word: String = chars[i..].iter().take_while(|c| c.is_alphabetic()).collect();
                let lit = match word.as_str() {
                    "True" => Some("true"),
                    "False" => Some("false"),
                    "None" => Some("null"),
                    _ => None,
                };
                if let Some(l) = lit {
                    out.push_str(l);
                    i += word.chars().count();
                    continue;
                }
                out.push(c);
            }
        }
        i += 1;
    }
    if quote.is_some() {
        out.push('"');
    }
    while let Some(c) = stack.pop() {
        let trimmed = out.trim_end().len();
        if out[..trimmed].ends_with(',') {
            out.truncate(trimmed - 1);
        }
        out.push(c);
    }
    out
}

/// Vérifie les arguments contre le schéma de l'outil et corrige les types évidents
/// ("5" pour un entier, "true" pour un booléen, un nombre pour une chaîne).
pub fn validate_args(name: &str, args: &mut Value) -> Result<()> {
    let Some(spec) = specs(true).into_iter().find(|s| s["function"]["name"] == name) else { return Ok(()) };
    let schema = &spec["function"]["parameters"];
    let Some(obj) = args.as_object_mut() else { bail!("les arguments doivent être un objet JSON") };
    let props = schema["properties"].as_object().cloned().unwrap_or_default();
    let expected = || {
        let required: Vec<&str> = schema["required"].as_array().map(|a| a.iter().filter_map(|v| v.as_str()).collect()).unwrap_or_default();
        props
            .iter()
            .map(|(k, v)| {
                let t = v["type"].as_str().unwrap_or("any");
                if required.contains(&k.as_str()) { format!("{k} ({t}, obligatoire)") } else { format!("{k} ({t})") }
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    for req in schema["required"].as_array().into_iter().flatten().filter_map(|v| v.as_str()) {
        if obj.get(req).is_none_or(Value::is_null) {
            bail!("argument manquant : {req}. Arguments de {name} : {}", expected());
        }
    }
    for (k, v) in obj.iter_mut() {
        let Some(t) = props.get(k).and_then(|p| p["type"].as_str()) else { continue };
        let ok = match (t, &*v) {
            ("string", Value::String(_)) | ("integer", Value::Number(_)) | ("boolean", Value::Bool(_)) => true,
            ("array", Value::Array(_)) | ("object", Value::Object(_)) | (_, Value::Null) => true,
            ("string", Value::Number(n)) => {
                *v = Value::String(n.to_string());
                true
            }
            ("integer", Value::String(x)) => match x.trim().parse::<i64>() {
                Ok(n) => {
                    *v = json!(n);
                    true
                }
                Err(_) => false,
            },
            ("boolean", Value::String(x)) => match x.trim().to_lowercase().as_str() {
                "true" | "yes" | "1" => {
                    *v = json!(true);
                    true
                }
                "false" | "no" | "0" => {
                    *v = json!(false);
                    true
                }
                _ => false,
            },
            // Tableau ou objet encodé en chaîne, parfois sans le crochet final.
            ("array" | "object", Value::String(x)) => {
                let parsed = serde_json::from_str::<Value>(x).or_else(|_| serde_json::from_str::<Value>(&repair_json(x)));
                match parsed {
                    Ok(inner) if (t == "array") == inner.is_array() && (t == "object") == inner.is_object() => {
                        *v = inner;
                        true
                    }
                    _ => false,
                }
            }
            _ => false,
        };
        if !ok {
            bail!("argument {k} : {t} attendu, reçu {v}. Arguments de {name} : {}", expected());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tolerance_tests {
    use super::*;

    #[test]
    fn todos_sent_as_a_truncated_string_without_status_are_accepted() {
        let mut args = json!({"todos": "[{\"content\": \"Un\", \"independent\": true}, {\"content\": \"Deux\"}"});
        validate_args("todo_write", &mut args).unwrap();
        let items: Vec<crate::types::TodoItem> = serde_json::from_value(args["todos"].clone()).unwrap();
        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|i| i.status == "pending") && items[0].independent);
        let mut bad = json!({"todos": "{\"content\": \"Un\"}"});
        assert!(validate_args("todo_write", &mut bad).is_err());
    }

    #[test]
    fn loose_edit_fixes_indentation() {
        let text = "fn main() {\n    let x = 1;\n    println!(\"{x}\");\n}\n";
        let Loose::Done(out) = loose_replace(text, "let x = 1;\nprintln!(\"{x}\");", "let x = 2;\nprintln!(\"{x}\");") else {
            panic!("pas de correspondance")
        };
        assert_eq!(out, "fn main() {\n    let x = 2;\n    println!(\"{x}\");\n}\n");
        assert!(matches!(loose_replace("a\n b\na\n b\n", "a\nb", "c"), Loose::Ambiguous(2)));
        assert!(closest_lines(text, "let y = 1;").contains("2\t    let x = 1;"));
    }

    #[test]
    fn repairs_common_json_mistakes() {
        assert_eq!(parse_args("{'path': 'a.txt',}").unwrap(), json!({"path": "a.txt"}));
        assert_eq!(parse_args("```json\n{\"a\": True, \"b\": None}\n```").unwrap(), json!({"a": true, "b": null}));
        assert_eq!(parse_args("{\"content\": \"l1\nl2\"}").unwrap(), json!({"content": "l1\nl2"}));
        assert_eq!(parse_args("{\"path\": \"a\"").unwrap(), json!({"path": "a"}));
        assert_eq!(parse_args("\"{\\\"path\\\": \\\"a\\\"}\"").unwrap(), json!({"path": "a"}));
        assert_eq!(parse_args("{'s': 'it\\'s'}").unwrap(), json!({"s": "it's"}));
    }

    #[test]
    fn validation_coerces_and_explains() {
        let mut a = json!({"path": "x", "offset": "10", "limit": 5});
        validate_args("read_file", &mut a).unwrap();
        assert_eq!(a["offset"], json!(10));
        let err = validate_args("edit_file", &mut json!({"path": "x"})).unwrap_err().to_string();
        assert!(err.contains("old_string") && err.contains("obligatoire"), "{err}");
        assert!(validate_args("read_file", &mut json!({"path": "x", "offset": "abc"})).is_err());
    }
}
