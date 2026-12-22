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
//! - `translate.rs` : une notification → ce que Willy en fait (pur) ;
//! - `open` : la conversation, le modèle que le compte accepte, les connecteurs laissés à un bot ;
//! - `converse` : un tour, jusqu'à `turn/completed` ;
//! - `approvals.rs` : ses demandes d'accord.

use super::reply::apply;
use super::rpc::{self, Connection, response_to};
use crate::agent::{Ctx, in_reply, permission_mode};
use crate::app_id;
use crate::room::desk::{self, Seat};
use crate::rounds::Cue;
use crate::types::*;
use anyhow::{Result, anyhow, bail};
use serde_json::{Map, Value, json};

mod approvals;
mod translate;

use approvals::decide;
use translate::Translator;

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
    offered["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["hidden"] != true)
        .filter_map(|m| m["model"].as_str().map(String::from))
        .collect()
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
    let answered = async {
        loop {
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
        }
    };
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
            format!(
                "Ton compte ne donne pas accès au modèle « {} ». Choisis-en un autre pour ce bot dans Réglages → Bots.{choices}",
                model.unwrap_or("?")
            )
        }
        Some("contextWindowExceeded") => format!("{name} s'est arrêté : la conversation est devenue trop longue pour lui."),
        Some("serverOverloaded") => format!("{name} s'est arrêté : les serveurs d'OpenAI sont surchargés. Réessaie dans un moment."),
        _ => format!("{name} s'est arrêté sur une erreur : {said}"),
    }
}

#[cfg(test)]
mod tests;
