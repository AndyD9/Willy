//! Ce que Codex raconte, traduit pour le fil : une notification → ce que Willy en fait (pur).

use crate::agents::{
    self,
    reply::{self, Reply, Step},
};
use crate::types::*;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Un fichier que Codex modifie : sa carte chez Willy, et où il écrit vraiment.
#[derive(Clone, Debug)]
pub(super) struct Change {
    pub(super) name: &'static str,
    pub(super) args: Value,
    pub(super) diff: String,
    pub(super) files: Vec<PathBuf>,
}

/// Traduit les notifications d'un tour.
pub struct Translator {
    /// Voir `agents::roots`.
    pub(super) roots: Vec<PathBuf>,
    /// La conversation suivie : celles de ses sous-agents passent par la même connexion.
    thread: String,
    /// Nom affiché de l'agent.
    name: String,
    pub(super) reply: Reply,
    /// Messages dont le texte est arrivé au fil de l'eau.
    streamed: HashSet<String>,
    /// Modifications annoncées : la demande d'accord ne donne que leur id.
    pub(super) changes: HashMap<String, Vec<Change>>,
}

impl Translator {
    pub fn new(root: &Path, thread: &str, name: &str) -> Self {
        Translator {
            roots: agents::roots(root),
            thread: thread.to_string(),
            name: name.to_string(),
            reply: Reply::default(),
            streamed: HashSet::new(),
            changes: HashMap::new(),
        }
    }

    pub fn read(&mut self, method: &str, params: &Value) -> Vec<Step> {
        if params["threadId"].as_str() != Some(&self.thread) {
            return vec![];
        }
        let delta = params["delta"].as_str().unwrap_or_default();
        match method {
            "item/agentMessage/delta" => {
                self.streamed.insert(params["itemId"].as_str().unwrap_or_default().to_string());
                self.reply.text(delta)
            }
            "item/reasoning/summaryTextDelta" => self.reply.thought(delta),
            "item/reasoning/summaryPartAdded" if params["summaryIndex"].as_u64() > Some(0) => self.reply.thought("\n\n"),
            "item/started" => self.started(&params["item"]),
            "item/completed" => self.completed(&params["item"]),
            "turn/plan/updated" => {
                let step = |s: &Value| TodoItem {
                    content: s["step"].as_str().unwrap_or_default().to_string(),
                    status: if s["status"] == "inProgress" { "in_progress" } else { s["status"].as_str().unwrap_or("pending") }.to_string(),
                    independent: false,
                };
                vec![Step::Plan(params["plan"].as_array().into_iter().flatten().map(step).collect())]
            }
            _ => vec![],
        }
    }

    /// Annonce un outil qui commence.
    fn started(&mut self, item: &Value) -> Vec<Step> {
        let id = item["id"].as_str().unwrap_or_default();
        match item["type"].as_str() {
            Some("commandExecution") => {
                let (name, args) = describe_command(&self.roots, item);
                self.reply.call(id, name, &args)
            }
            Some("fileChange") if !self.changes.contains_key(id) => {
                let changes: Vec<Change> =
                    item["changes"].as_array().into_iter().flatten().map(|c| describe_change(&self.roots, c)).collect();
                let steps = changes.iter().enumerate().flat_map(|(i, c)| self.reply.call(&change_id(id, i), c.name, &c.args)).collect();
                self.changes.insert(id.to_string(), changes);
                steps
            }
            Some("mcpToolCall") => self.reply.call(id, &mcp_name(item), &item["arguments"]),
            Some("collabAgentToolCall") if item["prompt"].is_string() => self.reply.call(id, "task", &json!({ "prompt": item["prompt"] })),
            _ => vec![],
        }
    }

    /// Le texte ou le résultat d'un élément fini.
    fn completed(&mut self, item: &Value) -> Vec<Step> {
        let id = item["id"].as_str().unwrap_or_default();
        // Un outil jamais annoncé l'est maintenant.
        let mut steps = self.started(item);
        let failed = item["status"].as_str().is_some_and(|s| s != "completed");
        match item["type"].as_str() {
            Some("agentMessage") => {
                let text = item["text"].as_str().unwrap_or_default();
                if !self.streamed.contains(id) && !text.is_empty() {
                    steps.extend(self.reply.text(text));
                }
                steps.extend(self.reply.close());
            }
            Some("commandExecution") => steps.extend(self.reply.result(id, &command_result(item), failed, vec![])),
            Some("fileChange") => {
                let text = if failed { status_text(item) } else { "ok" };
                for i in 0..self.changes.get(id).map_or(0, Vec::len) {
                    steps.extend(self.reply.result(&change_id(id, i), text, failed, vec![]));
                }
            }
            Some("mcpToolCall") => {
                let contents = || item["result"]["content"].as_array().into_iter().flatten();
                let mut said: Vec<&str> = contents().filter_map(|c| c["text"].as_str()).collect();
                said.extend(item["error"]["message"].as_str());
                let text = if said.is_empty() { status_text(item).to_string() } else { said.join("\n") };
                steps.extend(self.reply.result(id, &text, failed, reply::pictures(contents())));
            }
            Some("collabAgentToolCall") => steps.extend(self.reply.result(id, status_text(item), failed, vec![])),
            // Ceux-là ne disent ce qu'ils ont fait qu'une fois finis.
            Some("webSearch") => {
                let (name, args) = match item["action"]["url"].as_str() {
                    Some(url) => ("web_fetch", json!({ "url": url })),
                    None => ("web_search", json!({ "query": item["query"] })),
                };
                steps.extend(self.reply.call(id, name, &args));
                steps.extend(self.reply.result(id, "ok", false, vec![]));
            }
            Some("imageView") => {
                let path = agents::relative_to(&self.roots, item["path"].as_str().unwrap_or_default());
                steps.extend(self.reply.call(id, "read_file", &json!({ "path": path })));
                steps.extend(self.reply.result(id, "ok", false, vec![]));
            }
            Some("contextCompaction") => {
                let message = format!("{} a résumé le début de la conversation pour faire de la place.", self.name);
                steps.push(Step::Emit(AgentEvent::Notice { message }));
            }
            _ => {}
        }
        steps
    }

    pub fn finish(&mut self) -> Vec<Step> {
        self.reply.finish()
    }
}

/// Une modification de plusieurs fichiers a une carte par fichier.
fn change_id(item: &str, index: usize) -> String {
    if index == 0 { item.to_string() } else { format!("{item}.{index}") }
}

/// Un outil de serveur MCP, nommé comme le fait Claude Code.
fn mcp_name(item: &Value) -> String {
    agents::own_tool(format!("mcp__{}__{}", item["server"].as_str().unwrap_or("?"), item["tool"].as_str().unwrap_or("?")))
}

fn status_text(item: &Value) -> &'static str {
    match item["status"].as_str() {
        Some("declined") => "refusé",
        Some("failed") => "échec",
        _ => "ok",
    }
}

/// Une commande, montrée comme ce qu'elle fait quand Codex l'a reconnue : il lit, liste et cherche par
/// le shell.
fn describe_command(roots: &[PathBuf], item: &Value) -> (&'static str, Value) {
    let path = |action: &Value| agents::relative_to(roots, action["path"].as_str().unwrap_or("."));
    if let Some([action]) = item["commandActions"].as_array().map(Vec::as_slice) {
        match (action["type"].as_str(), action["query"].as_str()) {
            (Some("read"), _) => return ("read_file", json!({ "path": path(action) })),
            (Some("listFiles"), _) => return ("list_dir", json!({ "path": path(action) })),
            (Some("search"), Some(query)) => return ("grep", json!({ "pattern": query, "path": path(action) })),
            _ => {}
        }
    }
    ("bash", json!({ "command": unwrapped(item["command"].as_str().unwrap_or_default()) }))
}

/// La commande sans le shell qui la lance (`/bin/zsh -lc '…'`) ; telle quelle au moindre doute, car
/// c'est aussi ce que l'utilisateur lit avant de donner son accord.
pub(super) fn unwrapped(command: &str) -> String {
    let inner = || {
        let (shell, rest) = command.split_once(" -lc ").or_else(|| command.split_once(" -c "))?;
        if shell.contains(' ') || !shell.ends_with("sh") {
            return None;
        }
        if let Some(plain) = rest.strip_prefix('\'').and_then(|r| r.strip_suffix('\'')) {
            return (!plain.contains('\'')).then(|| plain.to_string());
        }
        let quoted = rest.strip_prefix('"').and_then(|r| r.strip_suffix('"'))?;
        let mut out = String::new();
        let mut chars = quoted.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => return None,
                '\\' => match chars.next()? {
                    escaped @ ('"' | '\\' | '$' | '`') => out.push(escaped),
                    other => out.extend(['\\', other]),
                },
                _ => out.push(c),
            }
        }
        Some(out)
    };
    inner().unwrap_or_else(|| command.to_string())
}

fn command_result(item: &Value) -> String {
    let output = item["aggregatedOutput"].as_str().unwrap_or_default().trim_end();
    match item["exitCode"].as_i64() {
        Some(code) if code != 0 => format!("{output}\n[code de sortie {code}]").trim_start().to_string(),
        _ if output.is_empty() => status_text(item).to_string(),
        _ => output.to_string(),
    }
}

fn describe_change(roots: &[PathBuf], change: &Value) -> Change {
    let raw = change["path"].as_str().unwrap_or_default();
    let diff = change["diff"].as_str().unwrap_or_default().to_string();
    let path = agents::relative_to(roots, raw);
    let moved = change["kind"]["move_path"].as_str();
    let (name, args) = match change["kind"]["type"].as_str() {
        Some("add") => ("write_file", json!({ "path": path, "content": diff })),
        Some("delete") => ("delete_file", json!({ "path": path })),
        _ => match moved {
            Some(to) => ("move_file", json!({ "path": path, "to": agents::relative_to(roots, to) })),
            None => {
                let (old, new) = sides(&diff);
                ("edit_file", json!({ "path": path, "old_string": old, "new_string": new }))
            }
        },
    };
    Change { name, args, diff, files: std::iter::once(raw).chain(moved).map(PathBuf::from).collect() }
}

/// L'avant et l'après que raconte un diff unifié. Ses morceaux sont séparés par une ligne « … ».
fn sides(diff: &str) -> (String, String) {
    let (mut old, mut new) = (String::new(), String::new());
    let mut inside = false;
    for line in diff.lines() {
        if line.starts_with("@@") {
            if inside {
                old.push_str("…\n");
                new.push_str("…\n");
            }
            inside = true;
            continue;
        }
        let Some(kind) = line.chars().next().filter(|_| inside) else { continue };
        let text = &line[kind.len_utf8()..];
        if matches!(kind, '-' | ' ') {
            old.extend([text, "\n"]);
        }
        if matches!(kind, '+' | ' ') {
            new.extend([text, "\n"]);
        }
    }
    (old, new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::shown::shown;

    /// Le shell qui lance une commande n'est pas montré ; une commande qu'on ne sait pas déballer sans
    /// risque de la déformer l'est telle quelle.
    #[test]
    fn the_shell_around_a_command_is_hidden() {
        assert_eq!(unwrapped("/bin/zsh -lc 'cat mot.txt'"), "cat mot.txt");
        assert_eq!(unwrapped(r#"/bin/zsh -lc "printf 'x' > \"a b\" && echo \$HOME""#), r#"printf 'x' > "a b" && echo $HOME"#);
        assert_eq!(unwrapped("bash -c 'ls'"), "ls");
        for kept in ["ls -la", r"/bin/zsh -lc 'echo '\''oui'\'''", r#"zsh -lc "a" "b""#, "git -c x=y log", "sudo sh -c 'rm a'"] {
            assert_eq!(unwrapped(kept), kept);
        }
    }

    #[test]
    fn commands_that_read_take_the_reading_cards() {
        let roots = [PathBuf::from("/projet")];
        let card = |actions: Value| {
            let (name, args) = describe_command(&roots, &json!({ "command": "/bin/zsh -lc 'x'", "commandActions": actions }));
            format!("{name} {args}")
        };
        assert_eq!(card(json!([{"type": "read", "path": "/projet/src/a.rs"}])), r#"read_file {"path":"src/a.rs"}"#);
        assert_eq!(card(json!([{"type": "listFiles", "path": null}])), r#"list_dir {"path":"."}"#);
        assert_eq!(card(json!([{"type": "search", "query": "TODO", "path": "/projet/src"}])), r#"grep {"pattern":"TODO","path":"src"}"#);
        assert_eq!(card(json!([{"type": "search", "query": null}])), r#"bash {"command":"x"}"#);
        assert_eq!(card(json!([{"type": "read", "path": "a"}, {"type": "unknown"}])), r#"bash {"command":"x"}"#);
    }

    /// Un diff unifié redevient un avant et un après, que la carte de Willy sait montrer.
    #[test]
    fn a_diff_gives_both_sides() {
        let (old, new) =
            sides("--- a\n+++ b\n@@ -1,2 +1,2 @@\n garde\n--- tiret\n+é neuf\n@@ -9 +9 @@\n-fin\n+FIN\n\\ No newline at end of file\n");
        assert_eq!((old.as_str(), new.as_str()), ("garde\n-- tiret\n…\nfin\n", "garde\né neuf\n…\nFIN\n"));
    }

    /// L'outil du salon garde le nom qu'il a pour tous.
    #[test]
    fn the_room_tool_keeps_its_name() {
        assert_eq!(mcp_name(&json!({ "server": crate::room::desk::SERVER, "tool": crate::room::PROPOSE })), crate::room::PROPOSE);
    }

    /// Les outils qui ne se disent qu'une fois finis, les connecteurs, et un fichier par carte.
    #[test]
    fn other_items_take_willy_cards() {
        let mut t = Translator::new(Path::new("/projet"), "t1", "Codex");
        let mut done = |item: Value| {
            shown(&t.read("item/completed", &json!({ "threadId": "t1", "item": item })))
                .into_iter()
                .filter(|s| !s.starts_with("store"))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            done(json!({"type": "webSearch", "id": "w1", "query": "willy", "action": {"type": "search"}})),
            [r#"call web_search {"query":"willy"}"#, "result false ok"]
        );
        assert_eq!(
            done(json!({"type": "webSearch", "id": "w2", "query": "", "action": {"type": "openPage", "url": "https://a.fr"}})),
            [r#"call web_fetch {"url":"https://a.fr"}"#, "result false ok"]
        );
        assert_eq!(
            done(
                json!({"type": "mcpToolCall", "id": "p1", "server": "figma", "tool": "lire", "arguments": {"n": 1}, "status": "failed", "error": {"message": "non"}})
            ),
            [r#"call mcp__figma__lire {"n":1}"#, "result true non"]
        );
        assert_eq!(
            done(json!({"type": "fileChange", "id": "f1", "status": "completed", "changes": [
                {"path": "/projet/a", "kind": {"type": "update"}, "diff": "@@ -1 +1 @@\n-x\n+y\n"},
                {"path": "/projet/b", "kind": {"type": "delete"}, "diff": "z"},
            ]})),
            [
                r#"call edit_file {"path":"a","old_string":"x\n","new_string":"y\n"}"#,
                r#"call delete_file {"path":"b"}"#,
                "result false ok",
                "result false ok"
            ]
        );
        assert_eq!(
            done(
                json!({"type": "commandExecution", "id": "c1", "command": "false", "status": "failed", "exitCode": 1, "aggregatedOutput": ""})
            )[1],
            "result true [code de sortie 1]"
        );
    }
}
