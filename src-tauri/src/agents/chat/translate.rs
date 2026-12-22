//! Ce que Claude Code raconte, traduit pour le fil : un événement JSON du CLI → ce que Willy en fait (pur,
//! testé sur des événements relevés sur le vrai CLI).

use crate::agents;
use crate::images::Picture;
use crate::types::*;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// Ce que Willy fait d'un événement du CLI.
#[derive(Debug)]
pub enum Step {
    /// Le CLI a ouvert la conversation.
    Started,
    Emit(Option<String>, AgentEvent),
    /// Images d'un résultat d'outil, à garder avant d'afficher ce résultat.
    Keep(Vec<Picture>),
    /// Enregistre le message, et l'annonce par cet événement.
    Store(Option<String>, Box<Message>, AgentEvent),
    Plan(Vec<TodoItem>),
    /// Le CLI demande s'il peut utiliser un outil.
    Ask(Ask),
    /// Demande du CLI que Willy ne sait pas traiter : à refuser, pour qu'il n'attende pas.
    Unsupported(String),
    /// Fin du tour, avec l'erreur éventuelle.
    Finished(Result<(), String>),
}

#[derive(Debug)]
pub struct Ask {
    pub request_id: String,
    /// Nom de l'outil chez le CLI.
    pub own_name: String,
    /// Nom de l'outil tel que Willy l'affiche, titre et détail de la question.
    pub tool: String,
    pub title: String,
    pub detail: String,
    /// Arguments d'origine, renvoyés tels quels au CLI si c'est accepté.
    pub input: Value,
    pub parent: Option<String>,
    /// L'appel d'outil qui la pose.
    pub call: Option<String>,
}

/// Traduit les événements d'un tour. `name` : nom de l'agent, pour les messages.
pub struct Translator {
    /// Voir `agents::roots`.
    roots: Vec<PathBuf>,
    name: String,
    pub started: bool,
    auth_failed: bool,
    /// Texte et réflexion déjà affichés au fil de l'eau, par fil (principal, ou sous-agent) : les
    /// blocs complets qui suivent ne doivent pas les répéter.
    streamed: HashMap<Option<String>, Streamed>,
    /// Chaque outil appelé : son nom affiché (pour nommer son résultat) et le fil où il est
    /// (pour y poser la demande d'autorisation).
    tools: HashMap<String, (String, Option<String>)>,
    /// Ceux qui n'ont pas encore rendu leur résultat.
    waiting: BTreeSet<String>,
}

#[derive(Default)]
struct Streamed {
    text: String,
    thinking: String,
}

/// Retire `block` de ce qui a été affiché au fil de l'eau. Renvoie false s'il n'y était pas : il
/// reste alors à afficher.
fn already_shown(streamed: &mut String, block: &str) -> bool {
    match streamed.find(block) {
        Some(at) if !block.is_empty() => {
            streamed.replace_range(..at + block.len(), "");
            true
        }
        _ => false,
    }
}

impl Translator {
    pub fn new(root: &Path, name: &str) -> Self {
        Translator {
            roots: agents::roots(root),
            name: name.to_string(),
            started: false,
            auth_failed: false,
            streamed: HashMap::new(),
            tools: HashMap::new(),
            waiting: BTreeSet::new(),
        }
    }

    /// Le tour s'est arrêté en route : le texte déjà affiché est gardé, et un outil resté sans résultat
    /// en reçoit un, comme pour les autres agents (`reply.rs`).
    pub fn finish(&mut self) -> Vec<Step> {
        let mut steps = vec![];
        for (parent, shown) in std::mem::take(&mut self.streamed) {
            if !shown.text.trim().is_empty() {
                let message = Message::assistant(shown.text);
                steps.push(Step::Store(parent, Box::new(message), AgentEvent::AssistantEnd));
            } else if !shown.thinking.is_empty() {
                steps.push(Step::Emit(parent, AgentEvent::AssistantEnd));
            }
        }
        for id in std::mem::take(&mut self.waiting) {
            let (name, parent) = self.tools.get(&id).cloned().unwrap_or_default();
            let content = "interrompu".to_string();
            let message = Message::tool_result(&id, &name, content.clone(), true);
            let event = AgentEvent::ToolResult { id, content, is_error: true, images: vec![] };
            steps.push(Step::Store(parent, Box::new(message), event));
        }
        steps
    }

    pub fn read(&mut self, v: &Value) -> Vec<Step> {
        let parent = v["parent_tool_use_id"].as_str().map(String::from);
        match v["type"].as_str().unwrap_or_default() {
            "system" => self.system(v),
            "stream_event" => self.delta(parent, &v["event"]),
            "assistant" => self.assistant(parent, v),
            "user" => self.tool_results(parent, &v["message"]["content"]),
            "control_request" => self.control(v),
            "result" => vec![Step::Finished(self.result(v))],
            _ => vec![],
        }
    }

    fn system(&mut self, v: &Value) -> Vec<Step> {
        match v["subtype"].as_str() {
            Some("init") if !self.started => {
                self.started = true;
                vec![Step::Started]
            }
            Some("compact_boundary") => {
                let message = format!("{} a résumé le début de la conversation pour faire de la place.", self.name);
                vec![Step::Emit(None, AgentEvent::Notice { message })]
            }
            _ => vec![],
        }
    }

    /// Texte ou réflexion qui arrive au fil de l'eau.
    fn delta(&mut self, parent: Option<String>, event: &Value) -> Vec<Step> {
        if event["type"] == "message_start" {
            self.streamed.remove(&parent);
        }
        if event["type"] != "content_block_delta" {
            return vec![];
        }
        let delta = &event["delta"];
        let shown = self.streamed.entry(parent.clone()).or_default();
        match delta["type"].as_str() {
            Some("text_delta") => {
                let text = delta["text"].as_str().unwrap_or_default().to_string();
                shown.text.push_str(&text);
                vec![Step::Emit(parent, AgentEvent::TextDelta { text })]
            }
            Some("thinking_delta") => {
                let text = delta["thinking"].as_str().unwrap_or_default().to_string();
                shown.thinking.push_str(&text);
                vec![Step::Emit(parent, AgentEvent::ReasoningDelta { text })]
            }
            _ => vec![],
        }
    }

    /// Un message complet du modèle : son texte (déjà affiché s'il est arrivé au fil de l'eau) ou
    /// un appel d'outil.
    fn assistant(&mut self, parent: Option<String>, v: &Value) -> Vec<Step> {
        // Message fabriqué par le CLI pour dire une erreur (« Not logged in ») : c'est le
        // résultat du tour qui la portera.
        if let Some(error) = v["error"].as_str() {
            self.auth_failed |= error == "authentication_failed";
            return vec![];
        }
        let mut steps = vec![];
        for block in v["message"]["content"].as_array().into_iter().flatten() {
            let shown = self.streamed.entry(parent.clone()).or_default();
            match block["type"].as_str() {
                Some("thinking") => {
                    let text = block["thinking"].as_str().unwrap_or_default().to_string();
                    if !already_shown(&mut shown.thinking, &text) {
                        steps.push(Step::Emit(parent.clone(), AgentEvent::ReasoningDelta { text }));
                    }
                }
                Some("text") => {
                    let text = block["text"].as_str().unwrap_or_default().to_string();
                    if !already_shown(&mut shown.text, &text) {
                        steps.push(Step::Emit(parent.clone(), AgentEvent::TextDelta { text: text.clone() }));
                    }
                    steps.push(if text.trim().is_empty() {
                        Step::Emit(parent.clone(), AgentEvent::AssistantEnd)
                    } else {
                        let message = Message::assistant(text);
                        Step::Store(parent.clone(), Box::new(message), AgentEvent::AssistantEnd)
                    });
                }
                Some("tool_use") => {
                    let id = block["id"].as_str().unwrap_or_default().to_string();
                    let (name, args) = translate_tool(&self.roots, block["name"].as_str().unwrap_or_default(), &block["input"]);
                    self.tools.insert(id.clone(), (name.clone(), parent.clone()));
                    self.waiting.insert(id.clone());
                    let arguments = args.to_string();
                    // Une réflexion affichée sans texte reste ouverte : on la ferme avant la carte.
                    steps.push(Step::Emit(parent.clone(), AgentEvent::AssistantEnd));
                    let call = ToolCall { id: id.clone(), name: name.clone(), arguments: arguments.clone() };
                    let message = Message { role: "assistant".into(), tool_calls: vec![call], ..Default::default() };
                    let event = AgentEvent::ToolCall { id, name: name.clone(), arguments };
                    steps.push(Step::Store(parent.clone(), Box::new(message), event));
                    if name == "todo_write" && parent.is_none() {
                        let items: Vec<TodoItem> = serde_json::from_value(args["todos"].clone()).unwrap_or_default();
                        steps.push(Step::Plan(items));
                    }
                }
                _ => {}
            }
        }
        steps
    }

    /// Les résultats d'outils reviennent dans un message « user ».
    fn tool_results(&mut self, parent: Option<String>, content: &Value) -> Vec<Step> {
        let mut steps = vec![];
        for block in content.as_array().into_iter().flatten() {
            if block["type"] != "tool_result" {
                continue;
            }
            let id = block["tool_use_id"].as_str().unwrap_or_default();
            self.waiting.remove(id);
            let text = crate::tools::clip(&result_text(&block["content"]), agents::RESULT_CHARS);
            let is_error = block["is_error"].as_bool().unwrap_or(false);
            let name = self.tools.get(id).map(|(name, _)| name.clone()).unwrap_or_default();
            let pictures = result_pictures(&block["content"]);
            let images: Vec<String> = pictures.iter().map(|p| p.name.clone()).collect();
            if !pictures.is_empty() {
                steps.push(Step::Keep(pictures));
            }
            let message = Message { images: images.clone(), ..Message::tool_result(id, &name, text.clone(), is_error) };
            let event = AgentEvent::ToolResult { id: id.to_string(), content: text, is_error, images };
            steps.push(Step::Store(parent.clone(), Box::new(message), event));
        }
        steps
    }

    fn control(&mut self, v: &Value) -> Vec<Step> {
        let request_id = v["request_id"].as_str().unwrap_or_default().to_string();
        let request = &v["request"];
        if request["subtype"] != "can_use_tool" {
            return vec![Step::Unsupported(request_id)];
        }
        let input = request["input"].clone();
        let call = request["tool_use_id"].as_str().filter(|id| self.tools.contains_key(*id)).map(String::from);
        let parent = call.as_ref().and_then(|id| self.tools.get(id)).and_then(|(_, parent)| parent.clone());
        let own_name = request["tool_name"].as_str().unwrap_or_default().to_string();
        let (tool, args) = translate_tool(&self.roots, &own_name, &input);
        let (title, detail) = crate::tools::describe(&tool, &args);
        vec![Step::Ask(Ask {
            request_id,
            own_name,
            tool,
            title,
            detail: crate::tools::clip(&detail, agents::DETAIL_CHARS),
            input,
            parent,
            call,
        })]
    }

    fn result(&self, v: &Value) -> Result<(), String> {
        if v["is_error"].as_bool() != Some(true) && v["subtype"] == "success" {
            return Ok(());
        }
        if self.auth_failed {
            return Err(format!(
                "{} n'est pas connecté à ton compte. Ouvre un terminal, lance `claude`, tape /login, puis renvoie ton message.",
                self.name
            ));
        }
        let said = v["result"].as_str().map(str::trim).filter(|s| !s.is_empty());
        let why = match (said, v["subtype"].as_str()) {
            (Some(text), _) => text.to_string(),
            (None, Some("error_max_turns")) => "nombre maximal d'étapes atteint".into(),
            (None, Some(other)) => other.replace('_', " "),
            (None, None) => "erreur inconnue".into(),
        };
        Err(format!("{} s'est arrêté sur une erreur : {why}", self.name))
    }
}

/// Texte d'un résultat d'outil : une chaîne, ou une liste de blocs (texte, image…).
fn result_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .map(|b| match b["type"].as_str() {
                Some("text") => b["text"].as_str().unwrap_or_default().to_string(),
                Some(other) => format!("[{other}]"),
                None => String::new(),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// Images d'un résultat d'outil (blocs `image` en base64), au plus `MAX_PER_RESULT`.
fn result_pictures(content: &Value) -> Vec<Picture> {
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| b["type"] == "image" && b["source"]["type"] == "base64")
        .filter_map(|b| Picture::new(b["source"]["media_type"].as_str().unwrap_or(""), b["source"]["data"].as_str().unwrap_or("")))
        .take(crate::images::MAX_PER_RESULT)
        .collect()
}

/// Un outil de Claude Code dans le vocabulaire de Willy, pour que le fil l'affiche avec la même
/// carte (lecture, modification avec diff, commande…). Les autres gardent leur nom et leurs
/// arguments.
fn translate_tool(roots: &[PathBuf], name: &str, input: &Value) -> (String, Value) {
    // Claude Code donne des chemins absolus : relatifs au dossier de la session quand ils y sont.
    let path = |key: &str| agents::relative_to(roots, input[key].as_str().unwrap_or_default());
    let (name, args) = match name {
        "Read" => ("read_file", json!({ "path": path("file_path"), "offset": input["offset"], "limit": input["limit"] })),
        "Write" => ("write_file", json!({ "path": path("file_path"), "content": input["content"] })),
        "Edit" => (
            "edit_file",
            json!({ "path": path("file_path"), "old_string": input["old_string"], "new_string": input["new_string"], "replace_all": input["replace_all"] }),
        ),
        "Bash" => ("bash", json!({ "command": input["command"] })),
        "Grep" => ("grep", json!({ "pattern": input["pattern"], "path": path("path") })),
        "Glob" => ("find_files", json!({ "pattern": input["pattern"] })),
        "LS" => ("list_dir", json!({ "path": path("path") })),
        "TodoWrite" => {
            let todos: Vec<Value> = input["todos"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|t| json!({ "content": t["content"], "status": t["status"] }))
                .collect();
            ("todo_write", json!({ "todos": todos }))
        }
        "Task" | "Agent" => ("task", json!({ "description": input["description"], "prompt": input["prompt"] })),
        other => return (agents::own_tool(other.to_string()), input.clone()),
    };
    (name.to_string(), without_nulls(args))
}

/// Les arguments que le CLI n'a pas donnés ne figurent pas dans la carte.
fn without_nulls(mut args: Value) -> Value {
    if let Some(map) = args.as_object_mut() {
        map.retain(|_, v| !v.is_null());
    }
    args
}

#[cfg(test)]
mod tests;
