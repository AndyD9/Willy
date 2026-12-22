//! Conversation avec un agent CLI par l'Agent Client Protocol (ACP, https://agentclientprotocol.com),
//! dans le fil de la session : JSON-RPC, une ligne par message, sur l'entrée et la sortie du CLI.
//! C'est la route d'un CLI qui parle ce protocole (Gemini CLI, `gemini --acp`) ; celle de Claude Code est dans `chat.rs`.
//!
//! Son processus reste ouvert d'un tour à l'autre (`rpc.rs`). Après un redémarrage de Willy, sa
//! conversation est rechargée (`session/load`) ; s'il l'a perdue, il en ouvre une nouvelle et reçoit le
//! compte rendu de tout ce qui s'est dit (`relay.rs`).
//!
//! Willy n'annonce aucune capacité de client (ni fichiers ni terminal) : l'agent lit, écrit et
//! lance ses commandes lui-même, dans le dossier de la session, et demande l'accord de Willy par
//! `session/request_permission` quand son mode le lui dit.
//!
//! - `Translator` : une notification `session/update` → ce que Willy en fait (pur) ;
//! - `turn` : un tour, de la demande au `stopReason`.

use super::reply::{self, Reply, Step, apply};
use super::rpc::{self, Connection, response_to};
use crate::agent::{Ctx, always_allowed, ask_permission_for, in_reply};
use crate::images::Picture;
use crate::rounds::Cue;
use crate::types::*;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Valeur de `ExternalAgent::chat` pour ce protocole.
pub const ACP: &str = "acp";
/// Version du protocole que Willy parle.
const PROTOCOL: u64 = 1;

/// Un tour : la réponse de l'agent dans le fil.
pub async fn run_turn(ctx: Ctx, agent: ExternalAgent, cue: Cue) {
    in_reply(&ctx, turn(&ctx, &agent, cue)).await
}

/// Modes où l'agent n'écrit rien sans demander, du plus strict au moins strict (ids de Gemini CLI).
const READING_MODES: [&str; 2] = ["plan", "default"];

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

/// Traduit les notifications `session/update` d'un tour.
pub struct Translator {
    /// Voir `super::roots`.
    roots: Vec<PathBuf>,
    reply: Reply,
}

impl Translator {
    pub fn new(root: &Path) -> Self {
        Translator { roots: super::roots(root), reply: Reply::default() }
    }

    /// `update` : le champ `update` d'une notification `session/update`.
    pub fn update(&mut self, update: &Value) -> Vec<Step> {
        let chunk = || update["content"]["text"].as_str().unwrap_or_default();
        match update["sessionUpdate"].as_str() {
            Some("agent_message_chunk") => self.reply.text(chunk()),
            Some("agent_thought_chunk") => self.reply.thought(chunk()),
            // Un outil jamais annoncé (l'agent n'envoie que la mise à jour) l'est maintenant.
            Some("tool_call" | "tool_call_update") => {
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

    /// Affiche et enregistre l'appel d'outil, s'il ne l'est pas déjà.
    fn announce(&mut self, call: &Value) -> Vec<Step> {
        let (name, args) = describe_tool(&self.roots, call);
        self.reply.call(call["toolCallId"].as_str().unwrap_or_default(), &name, &args)
    }

    /// Le résultat de l'outil, quand la mise à jour dit qu'il a fini.
    fn result(&mut self, update: &Value) -> Vec<Step> {
        let is_error = match update["status"].as_str() {
            Some("completed") => false,
            Some("failed") => true,
            _ => return vec![],
        };
        let id = update["toolCallId"].as_str().unwrap_or_default();
        self.reply.result(id, &result_text(update, is_error), is_error, result_pictures(update))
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
        (steps, name, title, crate::tools::clip(&detail, super::DETAIL_CHARS))
    }

    pub fn finish(&mut self) -> Vec<Step> {
        self.reply.finish()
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

/// Images du résultat d'un outil.
fn result_pictures(update: &Value) -> Vec<Picture> {
    reply::pictures(update["content"].as_array().into_iter().flatten().filter(|c| c["type"] == "content").map(|c| &c["content"]))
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

/// Lance l'agent et ouvre sa conversation : celle qu'il tenait pour cette session, ou une neuve
/// (dont il ne sait alors rien, voir `Store::set_conversation`).
async fn open(ctx: &Ctx, agent: &ExternalAgent) -> Result<Connection> {
    let mut conn = Connection::start(ctx, agent, None).await?;
    let name = &agent.name;
    let capabilities = json!({ "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false });
    let client = json!({ "name": "willy", "version": env!("CARGO_PKG_VERSION") });
    let hello = json!({ "protocolVersion": PROTOCOL, "clientCapabilities": capabilities, "clientInfo": client });
    let hello = conn.ask("initialize", hello, rpc::START).await?;
    if hello["protocolVersion"].as_u64() != Some(PROTOCOL) {
        bail!("{name} parle une autre version d'ACP ({}) que Willy ({PROTOCOL}).", hello["protocolVersion"]);
    }
    let cwd = ctx.root.to_string_lossy().to_string();
    let store = &ctx.state.store;
    let mut opened = None;
    if let Some(saved) = store.memory(&ctx.session_id, &ctx.bot)?.conversation.filter(|_| hello["agentCapabilities"]["loadSession"] == true)
    {
        let load = json!({ "sessionId": saved, "cwd": cwd, "mcpServers": [] });
        // Il a pu la perdre (conversation effacée de son côté) : une nouvelle prendra sa place.
        if let Ok(result) = conn.ask("session/load", load, rpc::OPEN).await {
            conn.conversation = saved;
            opened = Some(result);
        }
    }
    let result = match opened {
        Some(opened) => opened,
        None => {
            let result = conn.ask("session/new", json!({ "cwd": cwd, "mcpServers": [] }), rpc::OPEN).await;
            let result = result.map_err(|e| anyhow!(opening_error(agent, &format!("{e:#}"))))?;
            conn.conversation = result["sessionId"].as_str().ok_or_else(|| anyhow!("{name} n'a pas ouvert de conversation."))?.to_string();
            store.set_conversation(&ctx.session_id, &ctx.bot, &conn.conversation)?;
            result
        }
    };
    let modes = &result["modes"];
    conn.modes = modes["availableModes"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str().map(String::from)).collect();
    conn.mode = modes["currentModeId"].as_str().map(String::from);
    Ok(conn)
}

/// La marche à suivre quand l'erreur dit que l'agent demande une connexion.
fn login_hint(agent: &ExternalAgent, error: &str) -> Option<String> {
    let lower = error.to_lowercase();
    let asks = ["authentica", "auth required", "auth_required", "unauthorized", "log in", "login"].iter().any(|word| lower.contains(word));
    asks.then(|| format!("{} (Il dit : {error})", rpc::not_connected(agent, &agent.command)))
}

fn opening_error(agent: &ExternalAgent, error: &str) -> String {
    login_hint(agent, error).unwrap_or_else(|| format!("{} n'a pas pu ouvrir la conversation : {error}", agent.name))
}

fn turn_error(agent: &ExternalAgent, error: &str) -> String {
    login_hint(agent, error).unwrap_or_else(|| {
        if error.starts_with(&agent.name) { error.to_string() } else { format!("{} s'est arrêté sur une erreur : {error}", agent.name) }
    })
}

// ---------- tour ----------

async fn turn(ctx: &Ctx, agent: &ExternalAgent, cue: Cue) -> Result<()> {
    let opening = super::open(ctx, cue)?;

    let connections = &ctx.state.connections;
    let shared = connections.ready(ctx, agent, |_| true, open(ctx, agent)).await?;
    let mut conn = shared.lock().await;

    // Ce qu'il a manqué : la suite de la conversation menée sans lui, ou toute la conversation
    // s'il a dû en ouvrir une neuve.
    let seen = ctx.state.store.memory(&ctx.session_id, &ctx.bot)?.seen;
    let (mut prompt, relay) = opening.prompt(ctx, seen);
    if let Some(relay) = &relay {
        super::relay::announce(ctx, relay);
    }
    let introduction = ctx.settings.known_bot(&ctx.bot)?.introduction();
    if seen.is_none() || conn.introduction != introduction {
        // Le protocole n'a pas de place pour des consignes : elles ouvrent la conversation, et se
        // redisent si l'utilisateur change la fiche du bot.
        prompt.insert_str(0, &format!("[Willy] {introduction}\n\n"));
        conn.introduction = introduction;
    }

    let outcome = converse(ctx, agent, &mut conn, &prompt, opening.said).await;
    connections.rest(ctx, &mut conn);
    if !conn.alive() {
        connections.close(&ctx.session_id, Some(&ctx.bot));
    }
    outcome
}

/// Envoie la demande (le message `said` de la session) et suit la réponse de l'agent jusqu'à la fin
/// du tour.
async fn converse(ctx: &Ctx, agent: &ExternalAgent, conn: &mut Connection, prompt: &str, said: i64) -> Result<()> {
    let name = &agent.name;
    // Le mode de la session Willy, si l'agent le propose et n'y est pas déjà. Sans clavier, celui où
    // il ne fait que lire, ou à défaut celui où il demande tout (et se voit refuser).
    let offers = |mode: &str| conn.modes.iter().any(|m| m == mode);
    let mode = match READING_MODES.into_iter().find(|mode| offers(mode)) {
        _ if ctx.writes => mode_for(&crate::agent::permission_mode(ctx)),
        Some(mode) => mode,
        None => bail!("{name} ne sait pas répondre sans pouvoir modifier les fichiers : donne-lui le clavier."),
    };
    if conn.mode.as_deref() != Some(mode) && conn.modes.iter().any(|m| m == mode) {
        conn.ask("session/set_mode", json!({ "sessionId": conn.conversation, "modeId": mode }), rpc::OPEN).await?;
        conn.mode = Some(mode.to_string());
    }
    conn.skip_past();

    let content = json!([{ "type": "text", "text": prompt }]);
    let asked = conn.call("session/prompt", json!({ "sessionId": conn.conversation, "prompt": content })).await?;
    super::told(ctx, said)?;
    let mut translator = Translator::new(&ctx.root);
    let mut stop_by = None;
    // Quoi qu'il arrive en route, `finish` garde ensuite ce qui a été affiché.
    let answered = async {
        loop {
            let Some(message) = conn.hear(ctx, &mut stop_by).await? else {
                let _ = conn.notify("session/cancel", json!({ "sessionId": conn.conversation })).await;
                continue;
            };
            if let Some(result) = response_to(&message, asked) {
                return result;
            }
            match message["method"].as_str() {
                Some("session/update") => apply(ctx, translator.update(&message["params"]["update"]))?,
                Some("session/request_permission") => {
                    let params = &message["params"];
                    let (steps, tool, title, detail) = translator.asked(&params["toolCall"]);
                    apply(ctx, steps)?;
                    let written = written_file(&params["toolCall"]).map(|p| ctx.root.join(p));
                    let call = params["toolCall"]["toolCallId"].as_str().map(String::from);
                    let allowed = ctx.writes
                        && (always_allowed(ctx, &tool, written.as_deref())
                            || ask_permission_for(ctx, None, call, &tool, title, detail, written.as_deref()).await.is_ok());
                    let outcome = match option_for(&params["options"], allowed) {
                        Some(option) if !ctx.cancel.is_cancelled() => json!({ "outcome": "selected", "optionId": option }),
                        _ => json!({ "outcome": "cancelled" }),
                    };
                    conn.reply(&message, json!({ "outcome": outcome })).await?;
                }
                _ => conn.refuse(&message).await?,
            }
        }
    };
    let stopped: Result<Value> = answered.await;
    let finished = apply(ctx, translator.finish());
    if ctx.cancel.is_cancelled() {
        bail!("interrompu");
    }
    let result = stopped.map_err(|e| anyhow!(turn_error(agent, &format!("{e:#}"))))?;
    finished?;
    match result["stopReason"].as_str() {
        Some("end_turn") | None => Ok(()),
        Some("cancelled") => bail!("interrompu"),
        Some("refusal") => bail!("{name} a refusé de répondre."),
        Some("max_tokens") => bail!("{name} s'est arrêté : sa réponse a atteint la taille maximale."),
        Some("max_turn_requests") => bail!("{name} s'est arrêté : nombre maximal d'étapes atteint."),
        Some(other) => bail!("{name} s'est arrêté : {}.", other.replace('_', " ")),
    }
}

#[cfg(test)]
mod tests;
