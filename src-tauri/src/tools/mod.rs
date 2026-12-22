//! Outils mis à disposition de l'agent.

use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

mod args;
mod fs;
mod guard;
mod loose;
mod shell;
#[cfg(test)]
mod tolerance_tests;

pub use args::*;
pub use fs::*;
pub use guard::guarded;
use loose::*;
pub use shell::*;

/// Ce qu'un outil peut faire, pour décider s'il faut demander l'autorisation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Edit,
    Exec,
}

pub fn access(name: &str) -> Access {
    match name {
        "write_file" | "edit_file" | "canvas_frame" | "canvas_remove" => Access::Edit,
        "bash" | "server_start" => Access::Exec,
        // Une page de ce poste s'ouvre sans demander (voir `agent::dispatch`) ; hors de là, et pour
        // les sous-agents de recherche, le navigateur compte comme une action.
        name if crate::browser::is_tool(name) => Access::Exec,
        _ => Access::Read,
    }
}

/// Définition d'un outil au format OpenAI.
pub(crate) fn spec(name: &str, description: &str, parameters: Value) -> Value {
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
            "Run a shell command in the project folder and return its output. Waits for the command to end: for a server or any other long-running process, use server_start.",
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
                "mode": {"type": "string", "enum": ["research", "edit"], "description": "research: read and search tools, plus the MCP tools (faster, cannot write files or run commands). edit: can also write files and run commands. Default edit."}
            }, "required": ["description", "prompt"]}),
        ));
    }
    v
}

fn floor_boundary(s: &str, mut i: usize) -> usize {
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Le texte est-il passé par `clip`, qui en a retiré le milieu ?
pub fn is_clipped(s: &str) -> bool {
    s.contains(" caractères coupés] …\n")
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

/// Nom utilisable dans un nom de fichier : lettres, chiffres, tirets, 40 caractères au plus ;
/// `default` s'il n'en reste rien.
pub fn slug(name: Option<&str>, default: &str) -> String {
    let name: String = name
        .unwrap_or("")
        .trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' })
        .take(40)
        .collect();
    let name = name.trim_matches('-');
    if name.is_empty() { default.into() } else { name.into() }
}

/// Un nombre entier positif, même écrit entre guillemets (un petit modèle le fait).
pub fn number(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// Un nombre entier ramené dans `range` (une taille demandée par le modèle).
pub fn number_in(v: &Value, range: &std::ops::RangeInclusive<u32>) -> Option<u32> {
    number(v).map(|n| u32::try_from(n).unwrap_or(u32::MAX).clamp(*range.start(), *range.end()))
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args[key].as_str().ok_or_else(|| anyhow!("argument manquant : {key}"))
}

/// Lignes d'un fichier à écrire montrées avec la demande d'accord.
const PREVIEW_LINES: usize = 80;

/// Texte à montrer dans la demande d'autorisation.
pub fn describe(name: &str, args: &Value) -> (String, String) {
    let path = args["path"].as_str().unwrap_or("?");
    match name {
        "write_file" => {
            let content = args["content"].as_str().unwrap_or("");
            let mut preview = content.lines().take(PREVIEW_LINES).collect::<Vec<_>>().join("\n");
            // Qui donne son accord doit savoir qu'il ne voit pas tout.
            let hidden = content.lines().count().saturating_sub(PREVIEW_LINES);
            if hidden > 0 {
                let _ = write!(preview, "\n\n[… {hidden} lignes de plus]");
            }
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
            let everywhere = if args["replace_all"].as_bool() == Some(true) { " (partout où ce texte apparaît)" } else { "" };
            (format!("Modifier {path}{everywhere}"), d)
        }
        "delete_file" => (format!("Supprimer {path}"), String::new()),
        "move_file" => (args["to"].as_str().map_or(format!("Déplacer {path}"), |to| format!("Déplacer {path} vers {to}")), String::new()),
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
