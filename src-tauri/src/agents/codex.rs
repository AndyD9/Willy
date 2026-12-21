//! Conversation avec Codex, le CLI d'OpenAI, dans le fil de la session : `codex app-server`, en
//! JSON-RPC sur son entrée et sa sortie, avec le compte ChatGPT auquel l'utilisateur est connecté.
//!
//! Son processus reste ouvert d'un tour à l'autre (`rpc.rs`). Après un redémarrage de Willy, sa
//! conversation (« thread ») est reprise ; s'il l'a perdue, il en ouvre une nouvelle et reçoit le compte
//! rendu de tout ce qui s'est dit (`relay.rs`).
//!
//! La commande est marquée expérimentale : les formats viennent de `codex app-server
//! generate-json-schema` et d'échanges relevés sur la version 0.177.
//!
//! - `Translator` : une notification → ce que Willy en fait (pur) ;
//! - `open` : la conversation, le modèle que le compte accepte, les connecteurs laissés à un bot ;
//! - `converse` : un tour, jusqu'à `turn/completed` ;
//! - `decide` : ses demandes d'accord.

use super::reply::{self, apply, Reply, Step};
use super::rpc::{self, response_to, Connection};
use crate::agent::{acts_alone, always_allowed, ask_permission_for, in_reply, permission_mode, Ctx};
use crate::app_id;
use crate::room::desk::{self, Seat};
use crate::rounds::Cue;
use crate::tools::{clip, describe, guarded};
use crate::types::*;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Valeur de `ExternalAgent::chat` pour ce protocole.
pub const CODEX: &str = "codex";
/// Ce que Codex ajoute à ses outils et que son bac à sable ne borne pas : sans clavier, il ne l'a pas.
const EXTRAS: [&str; 4] = ["apps", "plugins", "hooks", "image_generation"];

/// Un tour : la réponse de Codex dans le fil.
pub async fn run_turn(ctx: Ctx, agent: ExternalAgent, cue: Cue) {
    in_reply(&ctx, turn(&ctx, &agent, cue)).await
}

/// Ce que Codex demande avant d'agir, et son bac à sable. Avec le clavier, il demande tout ce qui
/// n'est pas une simple lecture, et c'est Willy qui répond selon le mode de la session (`decide`).
/// Sans clavier, il ne peut rien écrire ni demander à le faire.
fn policy(writes: bool, willy_mode: &str) -> (&'static str, &'static str) {
    match willy_mode {
        _ if !writes => ("never", "readOnly"),
        "full" | "yolo" => ("never", "dangerFullAccess"),
        _ => ("untrusted", "workspaceWrite"),
    }
}

// ---------- traduction ----------

/// Un fichier que Codex modifie : sa carte chez Willy, et où il écrit vraiment.
#[derive(Clone, Debug)]
struct Change {
    name: &'static str,
    args: Value,
    diff: String,
    files: Vec<PathBuf>,
}

/// Traduit les notifications d'un tour.
pub struct Translator {
    /// Voir `super::roots`.
    roots: Vec<PathBuf>,
    /// La conversation suivie : celles de ses sous-agents passent par la même connexion.
    thread: String,
    /// Nom affiché de l'agent.
    name: String,
    reply: Reply,
    /// Messages dont le texte est arrivé au fil de l'eau.
    streamed: HashSet<String>,
    /// Modifications annoncées : la demande d'accord ne donne que leur id.
    changes: HashMap<String, Vec<Change>>,
}

impl Translator {
    pub fn new(root: &Path, thread: &str, name: &str) -> Self {
        Translator {
            roots: super::roots(root),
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
                let changes: Vec<Change> = item["changes"].as_array().into_iter().flatten().map(|c| describe_change(&self.roots, c)).collect();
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
                let path = super::relative_to(&self.roots, item["path"].as_str().unwrap_or_default());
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
    super::own_tool(format!("mcp__{}__{}", item["server"].as_str().unwrap_or("?"), item["tool"].as_str().unwrap_or("?")))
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
    let path = |action: &Value| super::relative_to(roots, action["path"].as_str().unwrap_or("."));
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
fn unwrapped(command: &str) -> String {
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
    let path = super::relative_to(roots, raw);
    let moved = change["kind"]["move_path"].as_str();
    let (name, args) = match change["kind"]["type"].as_str() {
        Some("add") => ("write_file", json!({ "path": path, "content": diff })),
        Some("delete") => ("delete_file", json!({ "path": path })),
        _ => match moved {
            Some(to) => ("move_file", json!({ "path": path, "to": super::relative_to(roots, to) })),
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

// ---------- ouverture ----------

/// Le droit avec lequel la conversation est ouverte : ses connecteurs ne se règlent qu'à ce moment.
fn rights(ctx: &Ctx) -> &'static str {
    if ctx.writes { "writes" } else { "reads" }
}

/// Les réglages de Codex que Willy remplace pour cette conversation. `servers` : les serveurs MCP de
/// l'utilisateur. `seat` : dans un salon, celui par lequel il propose une session.
fn overrides(writes: bool, servers: &Value, seat: Option<&Seat>) -> Value {
    // L'agent que l'app lance ne la pilote pas (voir `chat.rs`, `DISALLOWED_TOOLS`).
    let own = |name: &str| name == app_id::MCP_NAME || app_id::SIBLING_MCP_NAMES.contains(&name);
    let cut = servers.as_object().into_iter().flat_map(Map::keys).filter(|name| !writes || own(name));
    let cut: Map<String, Value> = cut.map(|name| (name.clone(), json!({ "enabled": false }))).collect();
    let mut all = json!({ "mcp_servers": cut });
    if let Some(seat) = seat {
        all["mcp_servers"][desk::SERVER] = json!({
            "url": seat.url,
            "bearer_token_env_var": desk::TOKEN_VAR,
            // Les outils du salon ont leurs propres bornes (voir `room::call`).
            "default_tools_approval_mode": "approve",
            // Codex range sinon les outils MCP parmi ceux que le modèle doit aller chercher : il ne voyait pas
            // celui-ci, et passait la demande à un autre bot.
            "omit_tools_from": ["deferred", "code_mode"],
        });
    }
    if !writes {
        all["features"] = EXTRAS.iter().map(|name| (name.to_string(), json!(false))).collect::<Map<_, _>>().into();
    }
    all
}

/// Le modèle à demander quand le bot n'en impose pas : celui des réglages de Codex (`set`) si le compte
/// le propose, sinon celui que le compte recommande. Tous les abonnements n'ont pas les mêmes.
fn model_for(set: &str, offered: &Value) -> String {
    let offered: Vec<&Value> = offered["data"].as_array().into_iter().flatten().collect();
    let name = |m: &Value| m["model"].as_str().map(String::from);
    if offered.iter().any(|m| m["model"] == set || m["id"] == set) {
        return set.to_string();
    }
    offered.iter().find(|m| m["isDefault"] == true).and_then(|m| name(m)).unwrap_or_else(|| set.to_string())
}

/// Ce que Willy dit de lui en ouvrant la connexion.
fn hello() -> Value {
    json!({ "clientInfo": { "name": "willy", "title": "Willy", "version": env!("CARGO_PKG_VERSION") } })
}

/// Les modèles que le compte propose à l'utilisateur, d'après la réponse à `model/list`.
fn shown(offered: &Value) -> Vec<String> {
    offered["data"].as_array().into_iter().flatten().filter(|m| m["hidden"] != true).filter_map(|m| m["model"].as_str().map(String::from)).collect()
}

/// Les modèles que le compte propose, demandés à un Codex lancé pour l'occasion, hors de toute
/// conversation : de quoi en choisir un avant le premier tour.
pub async fn models(agent: &ExternalAgent) -> Result<Vec<String>> {
    let home = crate::tools::home_dir().ok_or_else(|| anyhow!("dossier personnel introuvable"))?;
    let mut conn = Connection::launch(agent, &home, None, String::new()).await?;
    conn.ask("initialize", hello(), rpc::START).await?;
    conn.notify("initialized", json!({})).await?;
    Ok(shown(&conn.ask("model/list", json!({ "includeHidden": false }), rpc::OPEN).await?))
}

/// Lance Codex et ouvre sa conversation : celle qu'il tenait pour cette session, ou une neuve (dont il
/// ne sait alors rien, voir `Store::set_conversation`).
async fn open(ctx: &Ctx, agent: &ExternalAgent) -> Result<Connection> {
    let name = &agent.name;
    let bot = ctx.settings.known_bot(&ctx.bot)?;
    let failed = |e: anyhow::Error| anyhow!("{name} n'a pas pu ouvrir la conversation : {e:#}");
    let seat = desk::seat(ctx).await?;
    let mut conn = Connection::start(ctx, agent, seat.as_ref()).await?;
    conn.ask("initialize", hello(), rpc::START)
        .await
        .map_err(|e| anyhow!("{e:#}\nSa version ne convient peut-être pas à Willy : mets-le à jour avec `{} update`.", agent.command))?;
    conn.notify("initialized", json!({})).await?;

    let account = conn.ask("account/read", json!({}), rpc::OPEN).await.map_err(failed)?;
    if account["account"].is_null() && account["requiresOpenaiAuth"] == true {
        bail!(rpc::not_connected(agent, &format!("{} login", agent.command)));
    }

    let cwd = ctx.root.to_string_lossy().to_string();
    let config = conn.ask("config/read", json!({ "cwd": cwd }), rpc::OPEN).await.map_err(failed)?;
    let wanted = json!({
        "cwd": cwd,
        // Le plus strict en attendant le premier tour, qui dit les siens.
        "sandbox": "read-only",
        "approvalPolicy": "untrusted",
        "approvalsReviewer": "user",
        "developerInstructions": bot.introduction(),
        "config": overrides(ctx.writes, &config["config"]["mcp_servers"], seat.as_ref()),
    });
    let store = &ctx.state.store;
    let mut opened = None;
    if let Some(saved) = store.memory(&ctx.session_id, &ctx.bot)?.conversation {
        let mut resume = wanted.clone();
        resume["threadId"] = json!(saved);
        resume["excludeTurns"] = json!(true);
        // Il a pu la perdre (conversation effacée de son côté) : une nouvelle prendra sa place.
        opened = conn.ask("thread/resume", resume, rpc::OPEN).await.ok();
    }
    let fresh = opened.is_none();
    let opened = match opened {
        Some(opened) => opened,
        None => conn.ask("thread/start", wanted, rpc::OPEN).await.map_err(failed)?,
    };
    conn.conversation = opened["thread"]["id"].as_str().ok_or_else(|| anyhow!("{name} n'a pas ouvert de conversation."))?.to_string();
    conn.mode = Some(rights(ctx).to_string());
    if fresh {
        store.set_conversation(&ctx.session_id, &ctx.bot, &conn.conversation)?;
    }

    let set = opened["model"].as_str().unwrap_or_default();
    // Sans liste, Codex garde son modèle : c'est lui qui dira s'il ne va pas.
    let offered = conn.ask("model/list", json!({ "includeHidden": true }), rpc::OPEN).await.unwrap_or_default();
    let model = model_for(set, &offered);
    if fresh && model != set && bot.cli_model().is_none() {
        let message = format!("Ton compte ne propose pas {set}, le modèle réglé dans {name} : il répond avec {model}.");
        ctx.emit(None, AgentEvent::Notice { message });
    }
    conn.models = shown(&offered);
    conn.model = Some(model).filter(|m| !m.is_empty());
    Ok(conn)
}

// ---------- tour ----------

async fn turn(ctx: &Ctx, agent: &ExternalAgent, cue: Cue) -> Result<()> {
    let opening = super::open(ctx, cue)?;
    let connections = &ctx.state.connections;
    // Le clavier a changé de main : la conversation est rouverte avec les outils qui vont avec.
    // La fiche du bot aussi : ses consignes se donnent à l'ouverture.
    let introduction = ctx.settings.known_bot(&ctx.bot)?.introduction();
    let fits = |conn: &Connection| conn.mode.as_deref() == Some(rights(ctx)) && conn.introduction == introduction;
    let shared = connections.ready(ctx, agent, fits, open(ctx, agent)).await?;
    let mut conn = shared.lock().await;

    // Ce qu'il a manqué : la suite de la conversation menée sans lui, ou toute la conversation s'il a
    // dû en ouvrir une neuve.
    let seen = ctx.state.store.memory(&ctx.session_id, &ctx.bot)?.seen;
    let (prompt, relay) = opening.prompt(ctx, seen);
    if let Some(relay) = &relay {
        super::relay::announce(ctx, relay);
    }
    let outcome = converse(ctx, agent, &mut conn, &prompt, opening.said).await;
    connections.rest(ctx, &mut conn);
    if !conn.alive() {
        connections.close(&ctx.session_id, Some(&ctx.bot));
    }
    outcome
}

/// Envoie la demande (le message `said` de la session) et suit la réponse jusqu'à la fin du tour.
async fn converse(ctx: &Ctx, agent: &ExternalAgent, conn: &mut Connection, prompt: &str, said: i64) -> Result<()> {
    conn.skip_past();
    let thread = conn.conversation.clone();
    let model = ctx.settings.known_bot(&ctx.bot)?.cli_model().map(String::from).or_else(|| conn.model.clone());
    let (approval, sandbox) = policy(ctx.writes, &permission_mode(ctx));
    let request = json!({
        "threadId": thread,
        "input": [{ "type": "text", "text": prompt }],
        "approvalPolicy": approval,
        "sandboxPolicy": { "type": sandbox },
        "model": model,
    });
    let asked = conn.call("turn/start", request).await?;
    super::told(ctx, said)?;

    let mut translator = Translator::new(&ctx.root, &thread, &agent.name);
    // L'arrêt se demande par l'id du tour, que Codex donne en réponse.
    let mut turn_id: Option<String> = None;
    let mut stop_by = None;
    let mut stopping = false;
    // Quoi qu'il arrive en route, `finish` garde ensuite ce qui a été affiché.
    let answered = async { loop {
        if let Some(message) = conn.hear(ctx, &mut stop_by).await? {
            let params = &message["params"];
            if let Some(result) = response_to(&message, asked) {
                match result {
                    Ok(started) => turn_id = started["turn"]["id"].as_str().map(String::from),
                    Err(e) => bail!("{} s'est arrêté sur une erreur : {e:#}", agent.name),
                }
            } else if message["method"] == "turn/completed" && params["threadId"] == thread.as_str() {
                return Ok(params["turn"].clone());
            } else if message["id"].is_null() {
                apply(ctx, translator.read(message["method"].as_str().unwrap_or_default(), params))?;
            } else if message["method"].is_string() {
                match decide(ctx, &translator, &message).await {
                    Some(answer) => conn.reply(&message, answer).await?,
                    None => conn.refuse(&message).await?,
                }
            }
        }
        if let Some(turn_id) = turn_id.as_ref().filter(|_| stop_by.is_some() && !stopping) {
            stopping = true;
            let _ = conn.call("turn/interrupt", json!({ "threadId": thread, "turnId": turn_id })).await;
        }
    } };
    let ended: Result<Value> = answered.await;
    let finished = apply(ctx, translator.finish());
    if ctx.cancel.is_cancelled() {
        bail!("interrompu");
    }
    let ended = ended?;
    finished?;
    match ended["status"].as_str() {
        Some("interrupted") => bail!("interrompu"),
        Some("failed") => bail!(failure(agent, &ended["error"], model.as_deref(), &conn.models)),
        _ => Ok(()),
    }
}

/// Pourquoi le tour a échoué, avec ce que l'utilisateur peut y faire.
fn failure(agent: &ExternalAgent, error: &Value, model: Option<&str>, offered: &[String]) -> String {
    let name = &agent.name;
    let said = error["message"].as_str().unwrap_or("erreur inconnue");
    match error["codexErrorInfo"].as_str() {
        Some("unauthorized") => rpc::not_connected(agent, &format!("{} login", agent.command)),
        Some("usageLimitExceeded") => format!("{name} a atteint la limite de ton abonnement pour le moment : {said}"),
        Some("modelNotFound") => {
            let choices = if offered.is_empty() { String::new() } else { format!(" Ton compte propose : {}.", offered.join(", ")) };
            format!("Ton compte ne donne pas accès au modèle « {} ». Choisis-en un autre pour ce bot dans Réglages → Bots.{choices}", model.unwrap_or("?"))
        }
        Some("contextWindowExceeded") => format!("{name} s'est arrêté : la conversation est devenue trop longue pour lui."),
        Some("serverOverloaded") => format!("{name} s'est arrêté : les serveurs d'OpenAI sont surchargés. Réessaie dans un moment."),
        _ => format!("{name} s'est arrêté sur une erreur : {said}"),
    }
}

// ---------- accords ----------

/// Une question à poser avant de laisser Codex agir.
struct Question {
    tool: String,
    title: String,
    detail: String,
    /// Les fichiers modifiés, si ce n'est que cela.
    files: Vec<PathBuf>,
    /// L'un d'eux disparaît : Willy ne saurait pas le rendre, cela se demande même en mode Auto.
    deletes: bool,
    call: Option<String>,
}

/// La réponse à une demande de Codex ; None si Willy ne la connaît pas.
async fn decide(ctx: &Ctx, translator: &Translator, message: &Value) -> Option<Value> {
    let params = &message["params"];
    let verdict = |allowed: bool| match allowed {
        _ if ctx.cancel.is_cancelled() => "cancel",
        true => "accept",
        false => "decline",
    };
    match message["method"].as_str()? {
        "item/commandExecution/requestApproval" => {
            let allowed = allows(ctx, command_question(translator, params)).await;
            Some(json!({ "decision": verdict(allowed) }))
        }
        "item/fileChange/requestApproval" => {
            let allowed = match change_question(translator, params) {
                Some(question) => allows(ctx, question).await,
                // On ne donne pas son accord à une modification qu'on ne peut pas montrer.
                None => false,
            };
            Some(json!({ "decision": verdict(allowed) }))
        }
        // L'accord pour un outil de serveur MCP passe par une question du serveur ; ses autres
        // questions n'ont pas d'écran ici.
        "mcpServer/elicitation/request" => {
            let is_call = params["_meta"]["codex_approval_kind"] == "mcp_tool_call";
            let allowed = is_call && allows(ctx, connector_question(params)).await;
            Some(json!({ "action": verdict(allowed), "content": if allowed { json!({}) } else { Value::Null } }))
        }
        // Des droits plus larges pour la suite : Willy s'en tient aux demandes une à une.
        "item/permissions/requestApproval" => Some(json!({ "permissions": {}, "scope": "turn" })),
        _ => None,
    }
}

fn command_question(translator: &Translator, params: &Value) -> Question {
    let id = params["itemId"].as_str().unwrap_or_default();
    let call = translator.reply.knows(id).then(|| id.to_string());
    let host = params["networkApprovalContext"]["host"].as_str();
    let (tool, (title, mut detail)) = match (params["command"].as_str(), host) {
        (_, Some(host)) => ("network", (format!("Accéder à {host}"), params["command"].as_str().map(unwrapped).unwrap_or_default())),
        (command, None) => ("bash", describe("bash", &json!({ "command": unwrapped(command.unwrap_or_default()) }))),
    };
    let mut add = |label: &str, text: &str| detail.push_str(&format!("\n\n{label} : {text}"));
    if let Some(cwd) = params["cwd"].as_str().filter(|cwd| !translator.roots.iter().any(|root| root == Path::new(cwd))) {
        add("Dossier", cwd);
    }
    if let Some(reason) = params["reason"].as_str().filter(|r| !r.trim().is_empty()) {
        add("Raison donnée", reason);
    }
    Question { tool: tool.into(), title, detail: clip(&detail, super::DETAIL_CHARS), files: vec![], deletes: false, call }
}

fn change_question(translator: &Translator, params: &Value) -> Option<Question> {
    let id = params["itemId"].as_str()?;
    let changes = translator.changes.get(id).filter(|all| !all.is_empty())?;
    let described: Vec<(String, String)> = changes
        .iter()
        .map(|c| {
            let (title, detail) = describe(c.name, &c.args);
            // Le diff de Codex dit mieux ce qui change que l'avant et l'après, qui répètent ce qui reste.
            (title, if c.name == "write_file" { detail } else { c.diff.clone() })
        })
        .collect();
    let (tool, title, detail) = match described.as_slice() {
        [(title, detail)] => (changes[0].name, title.clone(), detail.clone()),
        all => {
            let each: Vec<String> = all.iter().map(|(title, detail)| format!("{title}\n{detail}")).collect();
            let tool = if changes.iter().any(|c| c.name == "delete_file") { "delete_file" } else { "edit_file" };
            (tool, format!("Modifier {} fichiers", all.len()), each.join("\n\n"))
        }
    };
    Some(Question {
        tool: tool.into(),
        title,
        detail: clip(&detail, super::DETAIL_CHARS),
        files: changes.iter().flat_map(|c| c.files.clone()).collect(),
        deletes: changes.iter().any(|c| c.name == "delete_file"),
        call: Some(id.to_string()),
    })
}

fn connector_question(params: &Value) -> Question {
    let server = params["serverName"].as_str().unwrap_or("?");
    let args = &params["_meta"]["tool_params"];
    let detail = if args.is_null() { String::new() } else { serde_json::to_string_pretty(args).unwrap_or_default() };
    Question {
        tool: format!("mcp__{server}"),
        title: format!("{server} : {}", params["message"].as_str().unwrap_or("utiliser un outil")),
        detail: clip(&detail, super::DETAIL_CHARS),
        files: vec![],
        deletes: false,
        call: None,
    }
}

/// Willy accepte-t-il ? De lui-même quand le mode de la session ou un « toujours » le permet, sinon
/// c'est l'utilisateur qui répond. Sans clavier, jamais.
async fn allows(ctx: &Ctx, question: Question) -> bool {
    if !ctx.writes {
        return false;
    }
    let Question { tool, title, detail, files, deletes, call } = question;
    let risky = files.iter().find(|file| guarded(&ctx.root, file).is_some());
    let ordinary = !files.is_empty() && risky.is_none() && !deletes;
    let passes = acts_alone(ctx) || (ordinary && permission_mode(ctx) == "auto");
    if passes || always_allowed(ctx, &tool, risky.map(PathBuf::as_path)) {
        return true;
    }
    // Une suppression ne s'annule pas, et plusieurs fichiers ne se relisent pas d'un coup d'œil : la
    // question n'est alors pas celle d'une modification ordinaire.
    let single = files.first().filter(|_| files.len() == 1 && !deletes);
    let written = risky.or(single);
    ask_permission_for(ctx, None, call, &tool, title, detail, written.map(PathBuf::as_path)).await.is_ok()
}

#[cfg(test)]
mod tests;
