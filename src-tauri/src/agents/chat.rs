//! Conversation avec Claude Code sans terminal, dans le fil de la session, comme le « Chat UI »
//! d'Orca : c'est toujours le CLI de l'utilisateur qui travaille (son abonnement, pas l'API), mais
//! Willy lui parle en JSON et affiche ses réponses, ses appels d'outils et ses demandes
//! d'autorisation avec les mêmes cartes que pour le modèle local.
//!
//! Un processus par tour : `claude -p --input-format stream-json --output-format stream-json`,
//! avec `--session-id` puis `--resume` sur l'id de la conversation du bot (`store/members.rs`). La
//! même conversation se reprend donc aussi dans le terminal (`agents.rs`).
//!
//! - `Translator` : un événement JSON du CLI → ce que Willy en fait (pur, testé sur des
//!   événements relevés sur le vrai CLI) ;
//! - `converse` : le processus, l'arrêt, les demandes d'autorisation (`can_use_tool`).

use crate::agent::{always_allowed, ask_permission_for, in_reply, Ctx};
use crate::app_id;
use crate::images::Picture;
use crate::room::desk;
use crate::rounds::Cue;
use crate::types::*;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, Command};
use tokio::time::Instant;

/// Valeur de `ExternalAgent::chat` pour le protocole de Claude Code.
pub const CLAUDE: &str = "claude";
/// Les modèles à proposer : Claude Code ne donne pas de liste, il comprend ces noms courts, qui
/// suivent ses nouvelles versions.
pub const MODELS: [&str; 3] = ["opus", "sonnet", "haiku"];

/// Outils retirés au CLI dans ce mode :
/// - `AskUserQuestion` : ses questions à choix n'ont pas d'écran ici, il les pose en texte ;
/// - ceux du serveur MCP de l'app (`claude mcp add … willy`, voir `supervise/`) et de ses sœurs
///   installées à côté (`app_id`), s'ils sont déclarés chez l'utilisateur : l'agent que l'app
///   lance ne la pilote pas.
static DISALLOWED_TOOLS: LazyLock<String> = LazyLock::new(|| {
    let servers = std::iter::once(&app_id::MCP_NAME).chain(app_id::SIBLING_MCP_NAMES);
    std::iter::once("AskUserQuestion".to_string()).chain(servers.map(|n| format!("mcp__{n}"))).collect::<Vec<_>>().join(",")
});
/// Tout ce que reçoit un bot sans clavier : de quoi lire le dossier et le web.
const READING_TOOLS: [&str; 5] = ["Read", "Grep", "Glob", "WebFetch", "WebSearch"];
/// Temps laissé à la sortie d'erreur pour se fermer une fois le CLI terminé.
const STDERR_GRACE: Duration = Duration::from_millis(500);
/// Après une demande d'arrêt, temps laissé au CLI pour conclure avant de le tuer.
const STOP_GRACE: Duration = Duration::from_secs(3);

/// Un tour : la réponse du CLI dans le fil.
pub async fn run_turn(ctx: Ctx, agent: ExternalAgent, cue: Cue) {
    in_reply(&ctx, turn(&ctx, &agent, cue)).await
}

async fn turn(ctx: &Ctx, agent: &ExternalAgent, cue: Cue) -> Result<()> {
    let opening = super::open(ctx, cue)?;
    // La conversation existe-t-elle déjà côté CLI ? Willy le note, mais c'est le CLI qui sait (elle a
    // pu s'ouvrir dans son terminal, ou se perdre) : s'il n'est pas d'accord, on recommence une fois
    // dans l'autre sens.
    let memory = ctx.state.store.memory(&ctx.session_id, &ctx.bot)?;
    let mut resume = memory.conversation.is_some();
    let mut seen = memory.seen;
    let conversation = memory.conversation.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let mut announced = None;
    for _ in 0..2 {
        // La session a pu avancer sans lui : il en reçoit le compte rendu avant le message.
        let (prompt, relay) = opening.prompt(ctx, seen);
        let talk = Talk { prompt, conversation: &conversation, resume, asked: opening.said };
        if let Some(relay) = relay.as_ref().filter(|r| announced != Some(r.messages)) {
            super::relay::announce(ctx, relay);
            announced = Some(relay.messages);
        }
        if converse(ctx, agent, &talk).await? == Outcome::Done {
            return Ok(());
        }
        resume = !resume;
        // Une conversation neuve ne se souvient de rien.
        seen = seen.filter(|_| resume);
    }
    bail!("{} n'a pas pu ouvrir la conversation de cette session.", agent.name)
}

/// Ce qu'un tour envoie au CLI, et dans quelle conversation.
struct Talk<'a> {
    prompt: String,
    conversation: &'a str,
    /// La reprendre, au lieu de l'ouvrir.
    resume: bool,
    /// Id du dernier message de la session que le CLI connaît une fois ceci envoyé.
    asked: i64,
}

/// Mode d'autorisation de Claude Code pour celui de la session Willy. Quand son mode lui dit de
/// demander, le CLI demande à Willy (`can_use_tool`), qui affiche la question dans le fil.
fn permission_mode(willy_mode: &str) -> &'static str {
    match willy_mode {
        "auto" => "acceptEdits",
        "full" | "yolo" => "bypassPermissions",
        // Les versions récentes l'appellent « manual » et acceptent encore ce nom, seul connu des autres.
        _ => "default",
    }
}

// ---------- traduction ----------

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
    /// Voir `super::roots`.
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
            roots: super::roots(root),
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
                let message = Message { role: "assistant".into(), content: shown.text, ..Default::default() };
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
                        let message = Message { role: "assistant".into(), content: text, ..Default::default() };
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
            let text = crate::tools::clip(&result_text(&block["content"]), super::RESULT_CHARS);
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
        vec![Step::Ask(Ask { request_id, own_name, tool, title, detail: crate::tools::clip(&detail, super::DETAIL_CHARS), input, parent, call })]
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
        .filter_map(|b| {
            Picture::new(b["source"]["media_type"].as_str().unwrap_or(""), b["source"]["data"].as_str().unwrap_or(""))
        })
        .take(crate::images::MAX_PER_RESULT)
        .collect()
}

/// Un outil de Claude Code dans le vocabulaire de Willy, pour que le fil l'affiche avec la même
/// carte (lecture, modification avec diff, commande…). Les autres gardent leur nom et leurs
/// arguments.
fn translate_tool(roots: &[PathBuf], name: &str, input: &Value) -> (String, Value) {
    // Claude Code donne des chemins absolus : relatifs au dossier de la session quand ils y sont.
    let path = |key: &str| super::relative_to(roots, input[key].as_str().unwrap_or_default());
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
        other => return (super::own_tool(other.to_string()), input.clone()),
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

// ---------- processus ----------

#[derive(Debug, PartialEq)]
enum Outcome {
    Done,
    /// Le CLI a refusé d'ouvrir la conversation de cette façon (`--resume` d'une conversation
    /// qu'il ne connaît pas, ou `--session-id` d'une conversation qui existe) : essayer l'autre.
    WrongStart,
}

/// Ce que le CLI écrit quand il refuse d'ouvrir la conversation (relevé sur Claude Code 2.1).
fn is_wrong_start(said: &str) -> bool {
    said.contains("No conversation found") || said.contains("is already in use")
}

/// Un CLI mort ferme son entrée : la suite de sa sortie le dira, et sa sortie d'erreur pourquoi. Un
/// envoi manqué n'est donc pas une erreur ici.
async fn send(stdin: &mut ChildStdin, value: Value) {
    if stdin.write_all(format!("{value}\n").as_bytes()).await.is_ok() {
        let _ = stdin.flush().await;
    }
}

/// La commande d'un tour : le CLI en mode JSON, lancé comme dans le terminal de l'utilisateur.
async fn command(ctx: &Ctx, agent: &ExternalAgent, conversation: &str, resume: bool) -> Result<Command> {
    let bot = ctx.settings.known_bot(&ctx.bot)?;
    let reading = READING_TOOLS.join(",");
    let seat = desk::seat(ctx).await?;
    // Le CLI met lui-même le jeton à la place de son nom : il n'est pas dans ses arguments.
    let servers = seat.as_ref().map(|seat| {
        let headers = json!({ "Authorization": format!("Bearer ${{{}}}", desk::TOKEN_VAR) });
        json!({ "mcpServers": { desk::SERVER: { "type": "http", "url": seat.url, "headers": headers } } }).to_string()
    });
    // Sans clavier, le mode de la session ne compte pas : le CLI demande tout, voir `decide`.
    let mode = if ctx.writes { permission_mode(&crate::agent::permission_mode(ctx)) } else { "default" };
    let mut introduction = bot.introduction();
    if cfg!(windows) {
        // Un CLI en `.cmd` passe par cmd.exe, qui coupe un argument à la fin de sa ligne.
        introduction = introduction.replace('\n', " ");
    }
    let mut before = vec![
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        // Les demandes d'autorisation arrivent sur la sortie, et Willy y répond sur l'entrée.
        "--permission-prompt-tool",
        "stdio",
        "--permission-mode",
        mode,
        "--disallowedTools",
        DISALLOWED_TOOLS.as_str(),
        "--append-system-prompt",
        &introduction,
    ];
    if !ctx.writes {
        // Les autres outils n'existent pas pour lui, ni les serveurs MCP de l'utilisateur.
        before.extend(["--tools", &reading, "--strict-mcp-config"]);
    }
    if let Some(servers) = &servers {
        before.extend(["--mcp-config", servers]);
    }
    if let Some(model) = bot.cli_model() {
        before.extend(["--model", model]);
    }
    let before: Vec<String> = before.into_iter().map(String::from).collect();
    let (found, conversation) = (agent.clone(), conversation.to_string());
    // Trouver le programme peut interroger le shell de connexion : hors du fil asynchrone.
    let program = tokio::task::spawn_blocking(move || super::program_with(&found, &conversation, resume, &before)).await??;
    Ok(super::command(&program, &ctx.root, seat.as_ref()))
}

/// Applique une étape du traducteur. Renvoie le résultat du tour quand c'est la dernière.
async fn apply(ctx: &Ctx, talk: &Talk<'_>, stdin: &mut ChildStdin, step: Step) -> Result<Option<Result<(), String>>> {
    match step {
        Step::Started => {
            ctx.state.store.set_conversation(&ctx.session_id, &ctx.bot, talk.conversation)?;
            super::told(ctx, talk.asked)?;
        }
        Step::Emit(parent, event) => ctx.emit(parent.as_deref(), event),
        Step::Keep(pictures) => {
            crate::images::keep(&ctx.state.data_dir, &ctx.session_id, &pictures);
        }
        Step::Store(parent, message, event) => super::record_own(ctx, parent.as_deref(), &message, event)?,
        Step::Plan(items) => {
            ctx.state.store.set_plan(&ctx.session_id, &items)?;
            ctx.emit(None, AgentEvent::Plan { items });
        }
        Step::Ask(ask) => {
            let response = decide(ctx, &ask).await;
            send(stdin, control_response(&ask.request_id, response)).await;
        }
        Step::Unsupported(request_id) => {
            let error = json!({ "subtype": "error", "request_id": request_id, "error": "not supported by Willy" });
            send(stdin, json!({ "type": "control_response", "response": error })).await;
        }
        Step::Finished(result) => return Ok(Some(result)),
    }
    Ok(None)
}

/// Lance le CLI pour un tour, lui envoie le message et suit sa réponse jusqu'au résultat.
async fn converse(ctx: &Ctx, agent: &ExternalAgent, talk: &Talk<'_>) -> Result<Outcome> {
    let mut command = command(ctx, agent, talk.conversation, talk.resume).await?;
    let mut child = command.spawn().map_err(|e| anyhow!("impossible de lancer {} : {e}", agent.name))?;
    let mut stdin = child.stdin.take().ok_or_else(|| anyhow!("entrée du CLI indisponible"))?;
    let stdout = child.stdout.take().ok_or_else(|| anyhow!("sortie du CLI indisponible"))?;
    let (errors, mut reading) = super::collect(child.stderr.take().ok_or_else(|| anyhow!("sortie d'erreur du CLI indisponible"))?);
    send(&mut stdin, json!({ "type": "user", "message": { "role": "user", "content": talk.prompt } })).await;

    let mut lines = BufReader::new(stdout).lines();
    let mut translator = Translator::new(&ctx.root, &agent.name);
    let mut stop_by: Option<Instant> = None;
    // Ce qui n'est pas du JSON : un message du shell de connexion, ou une erreur du CLI.
    let mut noise = String::new();
    let answered = async { loop {
        let line = tokio::select! {
            line = lines.next_line() => line?,
            _ = ctx.cancel.cancelled(), if stop_by.is_none() => {
                stop_by = Some(Instant::now() + STOP_GRACE);
                let interrupt = json!({ "type": "control_request", "request_id": "willy-stop", "request": { "subtype": "interrupt" } });
                send(&mut stdin, interrupt).await;
                continue;
            }
            _ = tokio::time::sleep_until(stop_by.unwrap_or_else(Instant::now)), if stop_by.is_some() => return Ok(None),
        };
        let Some(line) = line else { return Ok(None) };
        let Ok(event) = serde_json::from_str::<Value>(&line) else {
            if noise.len() < super::KEPT_BYTES {
                noise.push_str(&line);
                noise.push('\n');
            }
            continue;
        };
        let mut finished = None;
        for step in translator.read(&event) {
            finished = apply(ctx, talk, &mut stdin, step).await?.or(finished);
        }
        if finished.is_some() {
            return Ok(finished);
        }
    } };
    let answered: Result<Option<Result<(), String>>> = answered.await;
    if !matches!(answered, Ok(Some(Ok(())))) {
        for step in translator.finish() {
            apply(ctx, talk, &mut stdin, step).await?;
        }
    }
    // Entrée fermée : le CLI se termine. S'il traîne (ou s'il a été arrêté), on le tue.
    drop(stdin);
    if tokio::time::timeout(STOP_GRACE, child.wait()).await.is_err() {
        let _ = child.kill().await;
    }
    // Sa sortie d'erreur peut rester ouverte : on prend ce qui est arrivé.
    let _ = tokio::time::timeout(STDERR_GRACE, &mut reading).await;
    reading.abort();
    let said = format!("{noise}{}", String::from_utf8_lossy(&errors.lock().unwrap()));
    if ctx.cancel.is_cancelled() {
        bail!("interrompu");
    }
    if !translator.started && is_wrong_start(&said) {
        return Ok(Outcome::WrongStart);
    }
    match answered? {
        Some(Ok(())) => Ok(Outcome::Done),
        Some(Err(message)) => bail!(message),
        None => {
            bail!("{} s'est arrêté sans répondre. {}", agent.name, super::last_words(&said))
        }
    }
}

/// Réponse à une demande d'autorisation du CLI : l'outil déjà autorisé « toujours » passe, sinon
/// la question est posée dans le fil (à l'utilisateur, et au superviseur s'il y en a un).
async fn decide(ctx: &Ctx, ask: &Ask) -> Value {
    // Les outils du salon ont leurs propres bornes (voir `room::call`).
    if desk::own_name(&ask.own_name).is_some() && ctx.in_room() {
        return json!({ "behavior": "allow", "updatedInput": ask.input });
    }
    // Ses outils sont déjà limités à la lecture ; un CLI qui en aurait gardé d'autres ne s'en sert pas.
    if !ctx.writes && !READING_TOOLS.contains(&ask.own_name.as_str()) {
        return json!({ "behavior": "deny", "message": "Another bot holds the keyboard in this conversation: you can only read." });
    }
    // Claude Code écrit lui-même, où il veut : le chemin d'origine dit où.
    let written = match ask.tool.as_str() {
        "write_file" | "edit_file" => ask.input["file_path"].as_str().map(|p| ctx.root.join(p)),
        _ => None,
    };
    let verdict = if always_allowed(ctx, &ask.tool, written.as_deref()) {
        Ok(())
    } else {
        ask_permission_for(ctx, ask.parent.as_deref(), ask.call.clone(), &ask.tool, ask.title.clone(), ask.detail.clone(), written.as_deref()).await
    };
    match verdict {
        Ok(()) => json!({ "behavior": "allow", "updatedInput": ask.input }),
        Err(reason) => json!({ "behavior": "deny", "message": format!("{reason:#}") }),
    }
}

fn control_response(request_id: &str, response: Value) -> Value {
    json!({ "type": "control_response", "response": { "subtype": "success", "request_id": request_id, "response": response } })
}

#[cfg(test)]
mod tests;
