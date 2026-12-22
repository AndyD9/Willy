//! Outils de l'Assistant : ils agissent dans sa machine, par `willy-guest`, jamais sur le Mac.
//! Les noms et arguments des outils de fichiers et de `bash` sont ceux de Code ; les chemins
//! partent de `/home/willy`. Les outils `computer_*` voient l'écran (arbre d'accessibilité en
//! texte, et capture) et y jouent clavier et souris.

use crate::tools::{command_report, edited, numbered, spec};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};

/// Dossier de travail de l'agent dans la machine.
pub const HOME: &str = "/home/willy";

/// Délai laissé à l'écran pour se mettre à jour après un geste, avant de le regarder.
#[cfg(target_os = "macos")]
const SETTLE: std::time::Duration = std::time::Duration::from_millis(700);

/// Ce qu'un outil rend : le texte pour le modèle, et une image à montrer (capture, image lue).
pub struct Output {
    pub text: String,
    pub image: Option<(&'static str, Vec<u8>)>,
}

impl From<String> for Output {
    fn from(text: String) -> Self {
        Output { text, image: None }
    }
}

fn target_props() -> Value {
    json!({
        "element": {"type": "integer", "description": "Element number from the last computer_look"},
        "x": {"type": "integer", "description": format!("Screen x in pixels (screen is {}×{}), if no element", super::SCREEN.0, super::SCREEN.1)},
        "y": {"type": "integer", "description": "Screen y in pixels, if no element"}
    })
}

fn with_target(extra: Value) -> Value {
    let mut props = target_props();
    props.as_object_mut().unwrap().extend(extra.as_object().cloned().unwrap_or_default());
    props
}

/// Outils d'une conversation de l'Assistant.
pub fn specs() -> Vec<Value> {
    vec![
        spec(
            "bash",
            "Run a bash command in your computer, as user willy (passwordless sudo), in /home/willy. Returns its output. A GUI program started with & opens on your screen.",
            json!({"type": "object", "properties": {
                "command": {"type": "string"},
                "timeout_secs": {"type": "integer", "description": "Default 120, max 600"}
            }, "required": ["command"]}),
        ),
        spec(
            "read_file",
            "Read a text file in your computer. Returns numbered lines. Use offset/limit for long files.",
            json!({"type": "object", "properties": {
                "path": {"type": "string", "description": "File path, relative to /home/willy"},
                "offset": {"type": "integer", "description": "First line to read (1-based)"},
                "limit": {"type": "integer", "description": "Number of lines to read (default 500)"}
            }, "required": ["path"]}),
        ),
        spec(
            "write_file",
            "Create or overwrite a file in your computer with the given content.",
            json!({"type": "object", "properties": {
                "path": {"type": "string"},
                "content": {"type": "string"}
            }, "required": ["path", "content"]}),
        ),
        spec(
            "edit_file",
            "Replace a piece of text in a file of your computer. old_string must match once (indentation differences are tolerated) unless replace_all is true. Read the file first.",
            json!({"type": "object", "properties": {
                "path": {"type": "string"},
                "old_string": {"type": "string"},
                "new_string": {"type": "string"},
                "replace_all": {"type": "boolean"}
            }, "required": ["path", "old_string", "new_string"]}),
        ),
        spec(
            "list_dir",
            "List the files and folders in a directory of your computer.",
            json!({"type": "object", "properties": {
                "path": {"type": "string", "description": "Directory path, default /home/willy"}
            }}),
        ),
        spec(
            "find_files",
            "Find files in your computer by glob pattern, relative to /home/willy, e.g. 'Documents/**/*.pdf'.",
            json!({"type": "object", "properties": {
                "pattern": {"type": "string"}
            }, "required": ["pattern"]}),
        ),
        spec(
            "grep",
            "Search file contents in your computer with a regular expression (case-insensitive when the pattern is all lowercase). Returns path:line: text.",
            json!({"type": "object", "properties": {
                "pattern": {"type": "string", "description": "Regular expression"},
                "path": {"type": "string", "description": "File or folder to search, default /home/willy"},
                "glob": {"type": "string", "description": "Only search files matching this glob, e.g. '*.txt'"}
            }, "required": ["pattern"]}),
        ),
        spec(
            "request_internet",
            "Ask the user to switch Internet back on in your computer, when it is off (requests fail with « Internet est coupé ») and you need it. The user answers yes or no.",
            json!({"type": "object", "properties": {
                "reason": {"type": "string", "description": "What you need Internet for, in the user's language"}
            }, "required": ["reason"]}),
        ),
        spec(
            "request_folder",
            "Ask the user for one of the folders of their Mac, when the task needs files that are not in ~/Échange (for example ~/Documents/Factures). If they accept, it appears in ~/Mac/<name>, read only unless you ask to write. Ask only for the folder you need, not their whole home folder.",
            json!({"type": "object", "properties": {
                "path": {"type": "string", "description": "The folder on the Mac: /Users/… or ~/…"},
                "reason": {"type": "string", "description": "What you need it for, in the user's language"},
                "write": {"type": "boolean", "description": "You need to change, add or delete files there (default: read only)"}
            }, "required": ["path", "reason"]}),
        ),
        spec(
            "computer_look",
            "Look at your screen: the open windows and their elements as numbered text lines (role, name), and a screenshot. Use the numbers with the other computer_ tools.",
            json!({"type": "object", "properties": {}}),
        ),
        spec(
            "computer_click",
            "Click on your screen, on an element from computer_look or at x/y. Returns the screen afterwards.",
            json!({"type": "object", "properties": with_target(json!({
                "button": {"type": "string", "enum": ["left", "right", "middle"], "description": "Default left"},
                "double": {"type": "boolean", "description": "Double-click"}
            }))}),
        ),
        spec(
            "computer_type",
            "Type text on your screen, into the focused field or into an element (clicked first). Returns the screen afterwards.",
            json!({"type": "object", "properties": with_target(json!({
                "text": {"type": "string"},
                "enter": {"type": "boolean", "description": "Press Enter after typing"}
            })), "required": ["text"]}),
        ),
        spec(
            "computer_key",
            "Press keys on your screen, xdotool style, separated by spaces: 'Return', 'ctrl+l', 'alt+F4', 'Escape', 'Tab Tab Return'. Returns the screen afterwards.",
            json!({"type": "object", "properties": {
                "keys": {"type": "string"}
            }, "required": ["keys"]}),
        ),
        spec(
            "computer_scroll",
            "Scroll on your screen, over an element or at x/y. Returns the screen afterwards.",
            json!({"type": "object", "properties": with_target(json!({
                "direction": {"type": "string", "enum": ["up", "down"]},
                "amount": {"type": "integer", "description": "Wheel steps, default 5"}
            })), "required": ["direction"]}),
        ),
        spec(
            "computer_drag",
            "Drag with the mouse on your screen, from an element or x/y to to_x/to_y. Returns the screen afterwards.",
            json!({"type": "object", "properties": with_target(json!({
                "to_x": {"type": "integer"},
                "to_y": {"type": "integer"}
            })), "required": ["to_x", "to_y"]}),
        ),
    ]
}

/// Ce que l'agent apprend quand l'utilisateur lui rend la main, en tête du résultat de son
/// action suivante.
pub fn handback_text(note: &str) -> String {
    let said = if note.is_empty() { String::new() } else { format!(" Il dit : « {note} ».") };
    format!(
        "[L'utilisateur avait pris la main sur ta machine ; il te l'a rendue.{said} L'écran a pu changer : regarde-le avant d'y agir.]\n\n"
    )
}

/// Entre apostrophes pour bash.
pub(crate) fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Commande de `find_files` : le motif est développé par bash (globstar), depuis /home/willy.
fn find_command(pattern: &str) -> String {
    // Le motif reste sans guillemets pour être développé ; ce qui n'en fait pas partie est protégé.
    let special = |c: char| c.is_ascii() && !c.is_ascii_alphanumeric() && !"*?[]{}!,./-_~+@:=^%".contains(c);
    let pattern: String = pattern.chars().flat_map(|c| special(c).then_some('\\').into_iter().chain([c])).collect();
    format!("cd {HOME} && shopt -s globstar nullglob dotglob && for f in {pattern}; do echo \"$f\"; done | head -n 500")
}

/// Commande de `grep`.
fn grep_command(args: &Value) -> Result<String> {
    let pattern = args["pattern"].as_str().ok_or_else(|| anyhow!("argument manquant : pattern"))?;
    let case = if pattern.chars().any(char::is_uppercase) { "" } else { "i" };
    let glob = args["glob"].as_str().map(|g| format!(" --include={}", quoted(g))).unwrap_or_default();
    let path = quoted(args["path"].as_str().unwrap_or("."));
    Ok(format!(
        "cd {HOME} && grep -rnIE{case} --exclude-dir=.git --exclude-dir=.cache{glob} -e {} -- {path} | head -n 300 | cut -c1-500",
        quoted(pattern)
    ))
}

#[cfg(target_os = "macos")]
pub use run::execute;

#[cfg(target_os = "macos")]
mod run {
    use super::*;
    use crate::machine::guest::{Gesture, Guest, Target};
    use std::time::Duration;

    fn path(args: &Value) -> Result<&str> {
        args["path"].as_str().ok_or_else(|| anyhow!("argument manquant : path"))
    }

    fn target(args: &Value) -> Result<Target> {
        if let Some(element) = args["element"].as_u64() {
            return Ok(Target::Element { element: element as u32 });
        }
        match (args["x"].as_i64(), args["y"].as_i64()) {
            (Some(x), Some(y)) => Ok(Target::Point { x: x as i32, y: y as i32 }),
            _ => bail!("donne element (un numéro de computer_look) ou x et y"),
        }
    }

    /// L'écran : l'arbre en texte, et la capture.
    async fn look(g: &Guest, before: &str) -> Result<Output> {
        let look = g.look().await?;
        let shot = g.screenshot(None).await?;
        let mut text = format!("{before}Écran {}×{}. ", shot.width, shot.height);
        if look.text.trim().is_empty() {
            text.push_str("Aucune fenêtre ne s'expose à l'accessibilité : regarde la capture, ou vise par x/y.");
        } else {
            text.push_str(&format!("Éléments (numéro, rôle, nom) :\n{}", look.text));
            if look.truncated {
                text.push_str("\n… (liste coupée : ferme des fenêtres inutiles pour voir le reste)");
            }
        }
        Ok(Output { text, image: Some(("image/png", shot.png)) })
    }

    /// Un geste, puis l'écran tel qu'il est devenu.
    async fn act(g: &Guest, gestures: &[Gesture], done: &str) -> Result<Output> {
        for gesture in gestures {
            g.input(gesture).await?;
        }
        tokio::time::sleep(SETTLE).await;
        look(g, &format!("{done}\n\n")).await
    }

    /// Exécute un outil de l'Assistant dans la machine. `sees_images` : le modèle lit les images
    /// (une image lue par `read_file` lui est alors montrée).
    pub async fn execute(g: &Guest, name: &str, args: &Value, sees_images: bool) -> Result<Output> {
        Ok(match name {
            "bash" => {
                let command = args["command"].as_str().ok_or_else(|| anyhow!("argument manquant : command"))?;
                let secs = args["timeout_secs"].as_u64().unwrap_or(120).clamp(1, 600);
                let r = g.exec(command, None, Some(Duration::from_secs(secs)), |_| {}).await?;
                if r.timed_out {
                    bail!("délai de {secs} s dépassé, commande arrêtée");
                }
                command_report(&r.output, r.exit).into()
            }
            "read_file" => {
                let p = path(args)?;
                let bytes = g.read(p).await.map_err(|e| anyhow!("impossible de lire {p} : {e:#}"))?;
                if let Some(mime) = crate::images::mime_of(std::path::Path::new(p)) {
                    if !sees_images {
                        bail!(
                            "{p} est une image et tu ne lis pas les images : décris ce que tu en sais, ou demande à l'utilisateur de regarder"
                        );
                    }
                    return Ok(Output { text: format!("{p}\n[image {mime}]"), image: Some((mime, bytes)) });
                }
                let text = String::from_utf8(bytes)
                    .map_err(|_| anyhow!("{p} n'est pas un fichier texte : convertis-le avec une commande (pdftotext…)"))?;
                numbered(&text, args).into()
            }
            "write_file" => {
                let p = path(args)?;
                let content = args["content"].as_str().ok_or_else(|| anyhow!("argument manquant : content"))?;
                g.write(p, content.as_bytes()).await?;
                format!("Écrit {p} ({} lignes)", content.lines().count()).into()
            }
            "edit_file" => {
                let p = path(args)?;
                let bytes = g.read(p).await.map_err(|e| anyhow!("impossible de lire {p} : {e:#}"))?;
                let text = String::from_utf8(bytes).map_err(|_| anyhow!("{p} n'est pas un fichier texte"))?;
                let (updated, how) = edited(&text, args, p)?;
                g.write(p, updated.as_bytes()).await?;
                format!("Modifié {p} ({how})").into()
            }
            "list_dir" => {
                let p = args["path"].as_str().unwrap_or(".");
                let entries = g.list(p).await?;
                if entries.is_empty() {
                    return Ok("(dossier vide)".to_string().into());
                }
                let lines: Vec<String> =
                    entries.iter().map(|e| if e.dir { format!("{}/", e.name) } else { format!("{} ({} o)", e.name, e.size) }).collect();
                lines.join("\n").into()
            }
            "find_files" => {
                let pattern = args["pattern"].as_str().ok_or_else(|| anyhow!("argument manquant : pattern"))?;
                let r = g.exec(&find_command(pattern), None, Some(Duration::from_secs(60)), |_| {}).await?;
                if r.output.trim().is_empty() { "(aucun fichier)".to_string() } else { r.output }.into()
            }
            "grep" => {
                let r = g.exec(&grep_command(args)?, None, Some(Duration::from_secs(120)), |_| {}).await?;
                if r.output.trim().is_empty() { "(aucune correspondance)".to_string() } else { r.output }.into()
            }
            "computer_look" => look(g, "").await?,
            "computer_click" => {
                let button = match args["button"].as_str().unwrap_or("left") {
                    "right" => 3,
                    "middle" => 2,
                    _ => 1,
                };
                let count = if args["double"].as_bool().unwrap_or(false) { 2 } else { 1 };
                act(g, &[Gesture::Click { at: target(args)?, button, count }], "Cliqué.").await?
            }
            "computer_type" => {
                let text = args["text"].as_str().ok_or_else(|| anyhow!("argument manquant : text"))?;
                let mut gestures = Vec::new();
                if let Ok(at) = target(args) {
                    gestures.push(Gesture::Click { at, button: 1, count: 1 });
                }
                gestures.push(Gesture::Type { text: text.to_string() });
                if args["enter"].as_bool().unwrap_or(false) {
                    gestures.push(Gesture::Key { keys: "Return".into() });
                }
                act(g, &gestures, "Tapé.").await?
            }
            "computer_key" => {
                let keys = args["keys"].as_str().ok_or_else(|| anyhow!("argument manquant : keys"))?;
                act(g, &[Gesture::Key { keys: keys.to_string() }], "Touches envoyées.").await?
            }
            "computer_scroll" => {
                let steps = args["amount"].as_i64().unwrap_or(5).clamp(1, 50) as i32;
                let dy = if args["direction"] == "up" { -steps } else { steps };
                act(g, &[Gesture::Scroll { at: target(args)?, dy }], "Défilé.").await?
            }
            "computer_drag" => {
                let to = |k: &str| args[k].as_i64().map(|v| v as i32).ok_or_else(|| anyhow!("argument manquant : {k}"));
                act(g, &[Gesture::Drag { at: target(args)?, to_x: to("to_x")?, to_y: to("to_y")? }], "Glissé.").await?
            }
            other => bail!("outil inconnu dans la machine : {other}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_is_named_once_and_described() {
        let names: Vec<String> = specs().iter().map(|s| s["function"]["name"].as_str().unwrap().to_string()).collect();
        let unique: std::collections::HashSet<_> = names.iter().collect();
        assert_eq!(unique.len(), names.len());
        for s in specs() {
            assert!(s["function"]["description"].as_str().is_some_and(|d| !d.contains("project")), "{s}");
        }
        // Les outils de fichiers et bash gardent les arguments de Code.
        let code = crate::tools::specs(false);
        for name in ["bash", "read_file", "write_file", "edit_file", "list_dir", "find_files", "grep"] {
            let of =
                |list: &[Value]| list.iter().find(|s| s["function"]["name"] == name).unwrap()["function"]["parameters"]["required"].clone();
            assert_eq!(of(&specs()), of(&code), "{name}");
        }
    }

    #[test]
    fn the_handback_says_what_the_user_did() {
        assert!(handback_text("").contains("rendue. L'écran"));
        assert!(handback_text("j'ai accepté les cookies").contains("Il dit : « j'ai accepté les cookies »."));
    }

    #[test]
    fn commands_quote_what_they_must() {
        assert_eq!(quoted("l'été"), r"'l'\''été'");
        let g = grep_command(&json!({"pattern": "todo", "path": "Mes notes", "glob": "*.md"})).unwrap();
        assert!(g.contains("grep -rnIEi") && g.contains("--include='*.md'") && g.contains("-e 'todo' -- 'Mes notes'"), "{g}");
        assert!(grep_command(&json!({"pattern": "TODO"})).unwrap().contains("grep -rnIE "));
        let f = find_command("Mes docs/**/*.pdf");
        assert!(f.contains("for f in Mes\\ docs/**/*.pdf; do"), "{f}");
        let f = find_command("l'été/photo (1).{jpg,png}; rm x");
        assert!(f.contains(r"for f in l\'été/photo\ \(1\).{jpg,png}\;\ rm\ x; do"), "{f}");
    }
}
