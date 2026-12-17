//! Conversation avec un agent CLI par l'Agent Client Protocol (ACP, https://agentclientprotocol.com),
//! dans le fil de la session : JSON-RPC, une ligne par message, sur l'entrée et la sortie du CLI.
//! C'est la route de Gemini CLI (`gemini --acp`) ; celle de Claude Code est dans `chat.rs`.
//!
//! Le CLI met une dizaine de secondes à démarrer : son processus reste ouvert d'un tour à l'autre
//! (`Connections`, un par session). Après un redémarrage de Willy, sa conversation est rechargée
//! (`session/load`) ; s'il l'a perdue, il en ouvre une nouvelle et reçoit le compte rendu de tout
//! ce qui s'est dit (`relay.rs`).
//!
//! Willy n'annonce aucune capacité de client (ni fichiers ni terminal) : l'agent lit, écrit et
//! lance ses commandes lui-même, dans le dossier de la session, et demande l'accord de Willy par
//! `session/request_permission` quand son mode le lui dit.
//!
//! - `Translator` : une notification `session/update` → ce que Willy en fait (pur) ;
//! - `Connection` : le processus, les demandes et leurs réponses ;
//! - `turn` : un tour, de la demande au `stopReason`.

use crate::agent::{ask_permission_for, in_turn, say, Ctx};
use crate::images::Picture;
use crate::terminal;
use crate::types::*;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::mpsc;

/// Valeur de `ExternalAgent::chat` pour ce protocole.
pub const ACP: &str = "acp";
/// Version du protocole que Willy parle.
const PROTOCOL: u64 = 1;
/// Temps laissé au CLI pour démarrer et répondre à `initialize` (une dizaine de secondes pour
/// Gemini CLI, davantage au premier lancement).
const START: Duration = Duration::from_secs(120);
/// Temps laissé pour ouvrir ou recharger une conversation, et pour changer de mode.
const OPEN: Duration = Duration::from_secs(60);
/// Après une demande d'arrêt, temps laissé à l'agent pour conclure avant de le tuer.
const STOP_GRACE: Duration = Duration::from_secs(5);
/// Taille maximale d'un résultat d'outil gardé pour l'affichage.
const RESULT_CHARS: usize = 20_000;
/// Ce que Willy montre de la sortie d'erreur d'un agent qui s'arrête.
const SHOWN_CHARS: usize = 600;

/// Un tour : le message de l'utilisateur, puis la réponse de l'agent dans le fil.
pub async fn run_turn(ctx: Ctx, agent: ExternalAgent, message: Draft) {
    in_turn(&ctx, turn(&ctx, &agent, message)).await
}

/// Mode de l'agent pour celui de la session Willy (ids de Gemini CLI ; un agent qui ne les
/// connaît pas garde le sien).
fn mode_for(willy_mode: &str) -> &'static str {
    match willy_mode {
        "auto" => "autoEdit",
        "full" | "yolo" => "yolo",
        _ => "default",
    }
}

// ---------- traduction ----------

/// Ce que Willy fait d'une notification de l'agent.
#[derive(Debug)]
pub enum Step {
    Emit(AgentEvent),
    /// Images d'un résultat d'outil, à garder avant d'afficher ce résultat.
    Keep(Vec<Picture>),
    /// Enregistre le message, et l'annonce par cet événement.
    Store(Box<Message>, AgentEvent),
    Plan(Vec<TodoItem>),
}

/// Traduit les notifications `session/update` d'un tour.
pub struct Translator {
    /// Dossier de la session, tel que Willy le connaît et tel que le système le résout.
    roots: Vec<PathBuf>,
    /// Texte de la réponse en cours, pas encore enregistré.
    text: String,
    /// Une réponse (texte ou réflexion) est ouverte dans le fil.
    open: bool,
    /// Outils annoncés : nom chez Willy, et s'ils ont rendu leur résultat.
    tools: HashMap<String, (String, bool)>,
}

impl Translator {
    pub fn new(root: &Path) -> Self {
        let mut roots = vec![root.to_path_buf()];
        roots.extend(root.canonicalize().ok().filter(|real| real != root));
        Translator { roots, text: String::new(), open: false, tools: HashMap::new() }
    }

    /// `update` : le champ `update` d'une notification `session/update`.
    pub fn update(&mut self, update: &Value) -> Vec<Step> {
        let chunk = || update["content"]["text"].as_str().unwrap_or_default().to_string();
        match update["sessionUpdate"].as_str() {
            Some("agent_message_chunk") => {
                let text = chunk();
                self.text.push_str(&text);
                self.open = true;
                vec![Step::Emit(AgentEvent::TextDelta { text })]
            }
            Some("agent_thought_chunk") => {
                self.open = true;
                vec![Step::Emit(AgentEvent::ReasoningDelta { text: chunk() })]
            }
            Some("tool_call") => {
                let mut steps = self.announce(update);
                steps.extend(self.result(update));
                steps
            }
            Some("tool_call_update") => {
                // Un outil jamais annoncé (l'agent n'envoie que la mise à jour) l'est maintenant.
                let mut steps = self.announce(update);
                steps.extend(self.result(update));
                steps
            }
            Some("plan") => {
                let items = update["entries"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|e| TodoItem {
                        content: e["content"].as_str().unwrap_or_default().to_string(),
                        status: e["status"].as_str().unwrap_or("pending").to_string(),
                        independent: false,
                    })
                    .collect();
                vec![Step::Plan(items)]
            }
            _ => vec![],
        }
    }

    /// Ferme la réponse en cours : son texte est enregistré.
    fn flush(&mut self) -> Vec<Step> {
        if !self.open {
            return vec![];
        }
        self.open = false;
        let text = std::mem::take(&mut self.text);
        if text.trim().is_empty() {
            return vec![Step::Emit(AgentEvent::AssistantEnd)];
        }
        let message = Message { role: "assistant".into(), content: text, ..Default::default() };
        vec![Step::Store(Box::new(message), AgentEvent::AssistantEnd)]
    }

    /// Affiche et enregistre l'appel d'outil, s'il ne l'est pas déjà.
    fn announce(&mut self, call: &Value) -> Vec<Step> {
        let id = call["toolCallId"].as_str().unwrap_or_default().to_string();
        if id.is_empty() || self.tools.contains_key(&id) {
            return vec![];
        }
        let (name, args) = describe_tool(&self.roots, call);
        self.tools.insert(id.clone(), (name.clone(), false));
        let arguments = args.to_string();
        let mut steps = self.flush();
        let call = ToolCall { id: id.clone(), name: name.clone(), arguments: arguments.clone() };
        let message = Message { role: "assistant".into(), tool_calls: vec![call], ..Default::default() };
        steps.push(Step::Store(Box::new(message), AgentEvent::ToolCall { id, name, arguments }));
        steps
    }

    /// Le résultat de l'outil, quand la mise à jour dit qu'il a fini.
    fn result(&mut self, update: &Value) -> Vec<Step> {
        let is_error = match update["status"].as_str() {
            Some("completed") => false,
            Some("failed") => true,
            _ => return vec![],
        };
        let id = update["toolCallId"].as_str().unwrap_or_default();
        let Some((name, done)) = self.tools.get_mut(id) else { return vec![] };
        if std::mem::replace(done, true) {
            return vec![];
        }
        let text = crate::tools::clip(&result_text(update, is_error), RESULT_CHARS);
        let pictures = result_pictures(update);
        let images: Vec<String> = pictures.iter().map(|p| p.name.clone()).collect();
        let mut steps = vec![];
        if !pictures.is_empty() {
            steps.push(Step::Keep(pictures));
        }
        let message = Message { images: images.clone(), ..Message::tool_result(id, name, text.clone(), is_error) };
        let event = AgentEvent::ToolResult { id: id.to_string(), content: text, is_error, images };
        steps.push(Step::Store(Box::new(message), event));
        steps
    }

    /// L'outil d'une demande d'autorisation : annoncé s'il ne l'était pas, avec son nom chez
    /// Willy, le titre et le détail de la question.
    pub fn asked(&mut self, call: &Value) -> (Vec<Step>, String, String, String) {
        let steps = self.announce(call);
        let (name, args) = describe_tool(&self.roots, call);
        let (mut title, detail) = crate::tools::describe(&name, &args);
        match diffs(call).count() {
            0 | 1 => {}
            2 => title.push_str(" et un autre fichier"),
            n => title.push_str(&format!(" et {} autres fichiers", n - 1)),
        }
        (steps, name, title, crate::tools::clip(&detail, 4000))
    }

    /// Fin du tour : la réponse en cours est fermée, et un outil resté sans résultat (tour
    /// arrêté, agent tué) en reçoit un, pour que la conversation reste lisible par un autre moteur.
    pub fn finish(&mut self) -> Vec<Step> {
        let mut steps = self.flush();
        let mut open: Vec<(&String, &mut (String, bool))> = self.tools.iter_mut().filter(|(_, (_, done))| !done).collect();
        open.sort_by(|a, b| a.0.cmp(b.0));
        for (id, (name, done)) in open {
            *done = true;
            let text = "interrompu".to_string();
            let message = Message::tool_result(id, name, text.clone(), true);
            let event = AgentEvent::ToolResult { id: id.clone(), content: text, is_error: true, images: vec![] };
            steps.push(Step::Store(Box::new(message), event));
        }
        steps
    }
}

/// Les modifications de fichiers que contient un appel.
fn diffs(call: &Value) -> impl Iterator<Item = &Value> {
    call["content"].as_array().into_iter().flatten().filter(|c| c["type"] == "diff")
}

/// Le seul fichier que l'appel modifie. À plusieurs, la carte n'en montre qu'un : ce n'est plus une
/// modification qu'on relit d'un coup d'œil.
fn written_file(call: &Value) -> Option<&str> {
    let mut all = diffs(call);
    let path = all.next()?["path"].as_str();
    if call["kind"] == "edit" && all.next().is_none() { path } else { None }
}

/// Nom et arguments de l'outil dans le vocabulaire de Willy, d'après son genre (`kind`) : les
/// mêmes cartes que pour le modèle local. Les chemins sont donnés relatifs au dossier de la session.
fn describe_tool(roots: &[PathBuf], call: &Value) -> (String, Value) {
    let raw = &call["rawInput"];
    let title = call["title"].as_str().unwrap_or_default();
    let relative = |raw: &str| super::relative_to(roots, raw);
    let diff = diffs(call).next();
    let path = diff
        .and_then(|d| d["path"].as_str())
        .or_else(|| call["locations"][0]["path"].as_str())
        .or_else(|| ["path", "file_path", "absolute_path"].iter().find_map(|k| raw[k].as_str()))
        .map(relative);
    let or_title = |keys: &[&str]| keys.iter().find_map(|k| raw[k].as_str()).unwrap_or(title).to_string();
    let (name, args) = match call["kind"].as_str().unwrap_or("other") {
        "read" => ("read_file", json!({ "path": path })),
        "edit" => match diff {
            // Sans ancien texte, le fichier est nouveau.
            Some(d) if d["oldText"].as_str().unwrap_or_default().is_empty() => {
                ("write_file", json!({ "path": path, "content": d["newText"] }))
            }
            Some(d) => ("edit_file", json!({ "path": path, "old_string": d["oldText"], "new_string": d["newText"] })),
            None => ("edit_file", json!({ "path": path })),
        },
        "delete" => ("delete_file", json!({ "path": path })),
        "move" => ("move_file", json!({ "path": path })),
        "execute" => ("bash", json!({ "command": or_title(&["command"]) })),
        "search" => ("grep", json!({ "pattern": or_title(&["pattern", "query"]), "path": path })),
        "fetch" => ("web_fetch", json!({ "url": or_title(&["url"]) })),
        "think" => ("think", json!({ "thought": title })),
        _ => {
            // Outil propre à l'agent : son premier mot le nomme (« Save memory » → save).
            let word: String = title.chars().take_while(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
            let name = if word.is_empty() { "tool".to_string() } else { word };
            let args = if raw.is_object() { raw.clone() } else { json!({ "title": title }) };
            return (name, args);
        }
    };
    let mut args = args;
    if let Value::Object(map) = &mut args {
        map.retain(|_, v| !v.is_null());
    }
    (name.to_string(), args)
}

/// Texte du résultat d'un outil : son contenu en texte, sinon ce qu'il a modifié.
fn result_text(update: &Value, is_error: bool) -> String {
    let parts: Vec<String> = update["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| match c["type"].as_str() {
            Some("content") => c["content"]["text"].as_str().map(String::from),
            Some("diff") => c["path"].as_str().map(|p| format!("Modifié : {p}")),
            _ => None,
        })
        .collect();
    if !parts.is_empty() {
        return parts.join("\n");
    }
    match &update["rawOutput"] {
        Value::String(s) if !s.is_empty() => s.clone(),
        Value::Null | Value::String(_) => if is_error { "échec" } else { "ok" }.to_string(),
        other => other.to_string(),
    }
}

/// Images du résultat d'un outil (contenus `image` en base64), au plus `MAX_PER_RESULT`.
fn result_pictures(update: &Value) -> Vec<Picture> {
    update["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["type"] == "content" && c["content"]["type"] == "image")
        .filter_map(|c| Picture::new(c["content"]["mimeType"].as_str().unwrap_or(""), c["content"]["data"].as_str().unwrap_or("")))
        .take(crate::images::MAX_PER_RESULT)
        .collect()
}

/// L'option à renvoyer à l'agent pour ce verdict, parmi celles qu'il propose.
fn option_for(options: &Value, allow: bool) -> Option<String> {
    let (exact, family) = if allow { ("allow_once", "allow") } else { ("reject_once", "reject") };
    let all: Vec<&Value> = options.as_array().into_iter().flatten().collect();
    let kind = |o: &Value| o["kind"].as_str().unwrap_or_default().to_string();
    let chosen = all.iter().find(|o| kind(o) == exact).or_else(|| all.iter().find(|o| kind(o).starts_with(family)))?;
    chosen["optionId"].as_str().map(String::from)
}

// ---------- connexion ----------

/// Les agents ouverts : un processus par session, gardé d'un tour à l'autre.
#[derive(Default)]
pub struct Connections(Mutex<HashMap<String, Arc<tokio::sync::Mutex<Connection>>>>);

impl Connections {
    fn get(&self, session_id: &str) -> Option<Arc<tokio::sync::Mutex<Connection>>> {
        self.0.lock().unwrap().get(session_id).cloned()
    }

    fn put(&self, session_id: &str, connection: Connection) -> Arc<tokio::sync::Mutex<Connection>> {
        let shared = Arc::new(tokio::sync::Mutex::new(connection));
        self.0.lock().unwrap().insert(session_id.to_string(), shared.clone());
        shared
    }

    /// Ferme l'agent de la session : son processus s'arrête (dès la fin du tour en cours).
    pub fn close(&self, session_id: &str) {
        self.0.lock().unwrap().remove(session_id);
    }
}

pub struct Connection {
    /// Agent qui tourne (une session peut en changer).
    agent: String,
    /// Tué quand la connexion est lâchée.
    child: Child,
    stdin: ChildStdin,
    /// Messages de l'agent, lus au fur et à mesure ; fermé quand il s'arrête.
    incoming: mpsc::UnboundedReceiver<Value>,
    errors: Arc<Mutex<Vec<u8>>>,
    /// Id de la conversation chez l'agent.
    session: String,
    /// Modes qu'il propose, et celui qu'il applique.
    modes: Vec<String>,
    mode: Option<String>,
    next_id: u64,
}

impl Connection {
    async fn send(&mut self, message: Value) -> Result<()> {
        self.stdin.write_all(format!("{message}\n").as_bytes()).await?;
        Ok(self.stdin.flush().await?)
    }

    /// Envoie une demande ; renvoie son id, à attendre avec `answer` ou dans la boucle du tour.
    async fn call(&mut self, method: &str, params: Value) -> Result<u64> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).await?;
        Ok(id)
    }

    /// Attend la réponse à la demande `id`, hors d'un tour : les notifications sont ignorées
    /// (une conversation rechargée est rejouée ainsi) et les demandes de l'agent refusées.
    async fn answer(&mut self, id: u64, within: Duration, name: &str) -> Result<Value> {
        let waiting = async {
            loop {
                let Some(message) = self.incoming.recv().await else { bail!(self.stopped(name)) };
                if let Some(result) = response_to(&message, id) {
                    return result;
                }
                self.refuse(&message).await?;
            }
        };
        tokio::time::timeout(within, waiting).await.map_err(|_| anyhow!("{name} ne répond pas."))?
    }

    /// Répond « pas pris en charge » à une demande de l'agent, pour qu'il n'attende pas.
    async fn refuse(&mut self, message: &Value) -> Result<()> {
        if message["method"].is_string() && !message["id"].is_null() {
            let error = json!({ "code": -32601, "message": "not supported by Willy" });
            self.send(json!({ "jsonrpc": "2.0", "id": message["id"], "error": error })).await?;
        }
        Ok(())
    }

    /// Pourquoi l'agent s'est arrêté, d'après la fin de sa sortie d'erreur.
    fn stopped(&self, name: &str) -> String {
        let said = String::from_utf8_lossy(&self.errors.lock().unwrap()).trim().to_string();
        let tail = said.char_indices().rev().nth(SHOWN_CHARS - 1).map_or(said.as_str(), |(i, _)| &said[i..]);
        format!("{name} s'est arrêté. {tail}").trim().to_string()
    }

    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

/// Le résultat de la demande `id` si ce message en est la réponse.
fn response_to(message: &Value, id: u64) -> Option<Result<Value>> {
    if message["id"].as_u64() != Some(id) || message["method"].is_string() {
        return None;
    }
    Some(match message.get("error").filter(|e| !e.is_null()) {
        Some(error) => Err(anyhow!(rpc_error(error))),
        None => Ok(message["result"].clone()),
    })
}

/// Le message d'une erreur JSON-RPC : son détail quand l'agent en donne un.
fn rpc_error(error: &Value) -> String {
    error["data"]["details"].as_str().or_else(|| error["message"].as_str()).unwrap_or("erreur inconnue").to_string()
}

/// Clé du réglage où Willy garde l'id de la conversation que l'agent tient pour cette session.
fn session_key(session_id: &str, agent: &str) -> String {
    format!("agent_session:{session_id}:{agent}")
}

/// Lance l'agent et ouvre sa conversation. Le booléen dit s'il se souvient de la conversation
/// de cette session (rechargée) ; sinon elle est nouvelle pour lui.
async fn open(ctx: &Ctx, agent: &ExternalAgent) -> Result<(Connection, bool)> {
    let found = agent.clone();
    // Trouver le programme peut interroger le shell de connexion : hors du fil asynchrone.
    let program = tokio::task::spawn_blocking(move || super::chat_program(&found)).await??;
    let argv = terminal::argv(&program);
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .current_dir(&ctx.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for key in &program.unset {
        cmd.env_remove(key);
    }
    let mut child = cmd.spawn().map_err(|e| anyhow!("impossible de lancer {} : {e}", agent.name))?;
    let stdin = child.stdin.take().ok_or_else(|| anyhow!("entrée du CLI indisponible"))?;
    let stdout = child.stdout.take().ok_or_else(|| anyhow!("sortie du CLI indisponible"))?;
    let (errors, _) = super::chat::collect(child.stderr.take().ok_or_else(|| anyhow!("sortie d'erreur du CLI indisponible"))?);
    let (tx, incoming) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        // Ce qui n'est pas du JSON (un message du shell de connexion) est ignoré.
        while let Ok(Some(line)) = lines.next_line().await {
            if let Ok(message) = serde_json::from_str::<Value>(&line)
                && tx.send(message).is_err()
            {
                break;
            }
        }
    });
    let mut conn = Connection {
        agent: agent.id.clone(),
        child,
        stdin,
        incoming,
        errors,
        session: String::new(),
        modes: vec![],
        mode: None,
        next_id: 0,
    };
    let name = &agent.name;
    let capabilities = json!({ "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false });
    let client = json!({ "name": "willy", "version": env!("CARGO_PKG_VERSION") });
    let hello = json!({ "protocolVersion": PROTOCOL, "clientCapabilities": capabilities, "clientInfo": client });
    let id = conn.call("initialize", hello).await?;
    let hello = conn.answer(id, START, name).await?;
    if hello["protocolVersion"].as_u64() != Some(PROTOCOL) {
        bail!("{name} parle une autre version d'ACP ({}) que Willy ({PROTOCOL}).", hello["protocolVersion"]);
    }
    let cwd = ctx.root.to_string_lossy().to_string();
    let key = session_key(&ctx.session_id, &agent.id);
    let mut opened = None;
    if let Some(saved) = ctx.state.store.kv_get(&key)?.filter(|_| hello["agentCapabilities"]["loadSession"] == true) {
        let id = conn.call("session/load", json!({ "sessionId": saved, "cwd": cwd, "mcpServers": [] })).await?;
        // Il a pu la perdre (conversation effacée de son côté) : une nouvelle prendra sa place.
        if let Ok(result) = conn.answer(id, OPEN, name).await {
            conn.session = saved;
            opened = Some((result, true));
        }
    }
    let (result, remembers) = match opened {
        Some(opened) => opened,
        None => {
            let id = conn.call("session/new", json!({ "cwd": cwd, "mcpServers": [] })).await?;
            let result = conn.answer(id, OPEN, name).await.map_err(|e| anyhow!(login_hint(agent, &format!("{e:#}"))))?;
            conn.session = result["sessionId"].as_str().ok_or_else(|| anyhow!("{name} n'a pas ouvert de conversation."))?.to_string();
            ctx.state.store.kv_set(&key, &conn.session)?;
            (result, false)
        }
    };
    let modes = &result["modes"];
    conn.modes = modes["availableModes"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str().map(String::from)).collect();
    conn.mode = modes["currentModeId"].as_str().map(String::from);
    Ok((conn, remembers))
}

/// Une erreur d'ouverture, avec la marche à suivre quand l'agent demande une connexion.
fn login_hint(agent: &ExternalAgent, error: &str) -> String {
    let lower = error.to_lowercase();
    if lower.contains("auth") || lower.contains("log in") || lower.contains("login") {
        return format!(
            "{} n'est pas connecté à ton compte. Ouvre un terminal, lance `{}`, connecte-toi, puis renvoie ton message.",
            agent.name, agent.command
        );
    }
    format!("{} n'a pas pu ouvrir la conversation : {error}", agent.name)
}

// ---------- tour ----------

async fn turn(ctx: &Ctx, agent: &ExternalAgent, message: Draft) -> Result<()> {
    let Draft { text, attachments, sent_id } = message;
    let store = &ctx.state.store;
    let history = store.history(&ctx.session_id)?;
    let mut prompt = super::chat::prompt_text(&text, &attachments);
    let user =
        Message { role: "user".into(), content: text.clone(), attachments, agent: Some(agent.id.clone()), ..Default::default() };
    say(ctx, &user, sent_id)?;
    store.maybe_set_title(&ctx.session_id, &text, &user.attachments)?;

    // L'agent déjà ouvert pour cette session, s'il tourne encore ; sinon il est lancé.
    let mut shared = ctx.state.acp.get(&ctx.session_id);
    let usable = match &shared {
        Some(open) => {
            let mut conn = open.lock().await;
            conn.agent == agent.id && conn.alive()
        }
        None => false,
    };
    if !usable {
        shared = None;
    }
    let (shared, remembers) = match shared {
        Some(shared) => (shared, true),
        None => {
            let (conn, remembers) = tokio::select! {
                opened = open(ctx, agent) => opened?,
                _ = ctx.cancel.cancelled() => bail!("interrompu"),
            };
            (ctx.state.acp.put(&ctx.session_id, conn), remembers)
        }
    };
    let mut conn = shared.lock().await;

    // Ce qu'il a manqué : la suite de la conversation menée sans lui, ou toute la conversation
    // s'il ne s'en souvient plus (ni enregistré ni affiché).
    let relay = if remembers { super::relay::relay(&history, &agent.id, true) } else { super::relay::whole(&history) };
    if let Some(relay) = relay {
        prompt.insert_str(0, &relay.text);
        let message = format!(
            "{} reçoit avec ton message un compte rendu de ce qui s'est passé sans lui ({} messages).",
            agent.name, relay.messages
        );
        ctx.emit(None, AgentEvent::Notice { message });
    }

    let outcome = converse(ctx, agent, &mut conn, &prompt).await;
    if !conn.alive() {
        ctx.state.acp.close(&ctx.session_id);
    }
    outcome
}

fn apply(ctx: &Ctx, agent: &ExternalAgent, steps: Vec<Step>) -> Result<()> {
    for step in steps {
        match step {
            Step::Emit(event) => ctx.emit(None, event),
            Step::Keep(pictures) => {
                crate::images::keep(&ctx.state.data_dir, &ctx.session_id, &pictures);
            }
            Step::Store(mut message, event) => {
                message.agent = Some(agent.id.clone());
                ctx.record(None, &message, event)?;
            }
            Step::Plan(items) => {
                ctx.state.store.set_plan(&ctx.session_id, &items)?;
                ctx.emit(None, AgentEvent::Plan { items });
            }
        }
    }
    Ok(())
}

/// Envoie la demande et suit la réponse de l'agent jusqu'à la fin du tour.
async fn converse(ctx: &Ctx, agent: &ExternalAgent, conn: &mut Connection, prompt: &str) -> Result<()> {
    let name = &agent.name;
    // Le mode de la session Willy, si l'agent le propose et n'y est pas déjà.
    let mode = mode_for(&crate::agent::permission_mode(ctx));
    if conn.mode.as_deref() != Some(mode) && conn.modes.iter().any(|m| m == mode) {
        let id = conn.call("session/set_mode", json!({ "sessionId": conn.session, "modeId": mode })).await?;
        conn.answer(id, OPEN, name).await?;
        conn.mode = Some(mode.to_string());
    }
    // Restes d'une conversation rechargée (elle est rejouée en notifications).
    while conn.incoming.try_recv().is_ok() {}

    let content = json!([{ "type": "text", "text": prompt }]);
    let asked = conn.call("session/prompt", json!({ "sessionId": conn.session, "prompt": content })).await?;
    let mut translator = Translator::new(&ctx.root);
    let mut stopping = false;
    let stopped = loop {
        let message = tokio::select! {
            message = conn.incoming.recv() => message,
            _ = ctx.cancel.cancelled(), if !stopping => {
                stopping = true;
                let cancel = json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": conn.session } });
                let _ = conn.send(cancel).await;
                continue;
            }
            // Il ne conclut pas : le processus est tué (la conversation se rechargera).
            _ = tokio::time::sleep(STOP_GRACE), if stopping => {
                let _ = conn.child.start_kill();
                break Err(anyhow!("interrompu"));
            }
        };
        let Some(message) = message else { break Err(anyhow!(conn.stopped(name))) };
        if let Some(result) = response_to(&message, asked) {
            break result;
        }
        match message["method"].as_str() {
            Some("session/update") => apply(ctx, agent, translator.update(&message["params"]["update"]))?,
            Some("session/request_permission") => {
                let params = &message["params"];
                let (steps, tool, title, detail) = translator.asked(&params["toolCall"]);
                apply(ctx, agent, steps)?;
                let written = written_file(&params["toolCall"]).map(|p| ctx.root.join(p));
                let guarded = written.as_deref().is_some_and(|p| crate::tools::guarded(&ctx.root, p).is_some());
                let always = !guarded && ctx.state.session(&ctx.session_id, |s| s.always_allowed.contains(&tool));
                let call = params["toolCall"]["toolCallId"].as_str().map(String::from);
                let allowed = always || ask_permission_for(ctx, None, call, &tool, title, detail, written.as_deref()).await.is_ok();
                let outcome = match option_for(&params["options"], allowed) {
                    Some(option) if !ctx.cancel.is_cancelled() => json!({ "outcome": "selected", "optionId": option }),
                    _ => json!({ "outcome": "cancelled" }),
                };
                conn.send(json!({ "jsonrpc": "2.0", "id": message["id"], "result": { "outcome": outcome } })).await?;
            }
            _ => conn.refuse(&message).await?,
        }
    };
    apply(ctx, agent, translator.finish())?;
    if ctx.cancel.is_cancelled() {
        bail!("interrompu");
    }
    let result = stopped.map_err(|e| anyhow!(login_hint_or(agent, &format!("{e:#}"))))?;
    match result["stopReason"].as_str() {
        Some("end_turn") | None => Ok(()),
        Some("cancelled") => bail!("interrompu"),
        Some("refusal") => bail!("{name} a refusé de répondre."),
        Some("max_tokens") => bail!("{name} s'est arrêté : sa réponse a atteint la taille maximale."),
        Some("max_turn_requests") => bail!("{name} s'est arrêté : nombre maximal d'étapes atteint."),
        Some(other) => bail!("{name} s'est arrêté : {}.", other.replace('_', " ")),
    }
}

/// Une erreur en cours de tour : la marche à suivre si c'est la connexion au compte, sinon l'erreur.
fn login_hint_or(agent: &ExternalAgent, error: &str) -> String {
    let hint = login_hint(agent, error);
    if hint.contains("n'est pas connecté") {
        hint
    } else if error.starts_with(&agent.name) {
        error.to_string()
    } else {
        format!("{} s'est arrêté sur une erreur : {error}", agent.name)
    }
}

#[cfg(test)]
mod tests;
