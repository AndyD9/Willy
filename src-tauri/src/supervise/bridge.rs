//! `willy mcp` : le serveur de pilotage en stdio, pour toute app qui parle MCP (Claude Desktop,
//! l'app ChatGPT, Gemini CLI, VS Code, LM Studio…). L'app lance cette commande, lui écrit une
//! requête JSON-RPC par ligne et lit une réponse par ligne ; la passerelle les relaie au serveur
//! HTTP de la fenêtre de Willy, qui doit être ouverte.
//!
//! Le port et le jeton sont relus dans les réglages à chaque requête : la config de l'app ne
//! contient aucun secret, et un nouveau jeton ne la casse pas.

use crate::store::Store;
use anyhow::{anyhow, bail, Context as _, Result};
use serde_json::{json, Value};
use std::io::{BufRead, Write};

/// `willy mcp`. Renvoie le code de sortie.
pub fn main() -> i32 {
    match run() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("willy mcp : {e:#}");
            1
        }
    }
}

fn run() -> Result<()> {
    let store = Store::open(&crate::database_path(&crate::headless::data_dir()?))?;
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let http = reqwest::Client::new();
    let mut session = None;
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let line = line.context("lecture de l'entrée standard")?;
        if line.trim().is_empty() {
            continue;
        }
        let target = target(&store);
        let reply = runtime.block_on(async {
            let (url, token) = target?;
            relay(&http, &url, &token, &line, &mut session).await
        });
        if let Some(text) = answer(&line, reply) {
            writeln!(out, "{text}")?;
            out.flush()?;
        }
    }
    Ok(())
}

/// Adresse et jeton du serveur de la fenêtre, d'après les réglages.
fn target(store: &Store) -> Result<(String, String)> {
    let settings = store.settings()?;
    if !settings.supervise_enabled {
        bail!("le pilotage est coupé : active-le dans Willy, Réglages → Pilotage");
    }
    let token = store.kv_get(super::TOKEN_KEY)?.ok_or_else(|| anyhow!("pas encore de jeton : ouvre Réglages → Pilotage dans Willy"))?;
    Ok((format!("http://127.0.0.1:{}/mcp", settings.supervise_port), token))
}

/// Envoie une ligne au serveur. `None` : rien à répondre (une notification).
async fn relay(http: &reqwest::Client, url: &str, token: &str, line: &str, session: &mut Option<String>) -> Result<Option<String>> {
    let mut req = http
        .post(url)
        .bearer_auth(token)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(line.to_string());
    if let Some(s) = session.as_deref() {
        req = req.header(super::server::SESSION_HEADER, s);
    }
    let res = req.send().await.map_err(|_| anyhow!("Willy ne répond pas ({url}) : ouvre l'app"))?;
    if let Some(s) = res.headers().get(super::server::SESSION_HEADER).and_then(|v| v.to_str().ok()) {
        *session = Some(s.to_string());
    }
    let status = res.status();
    if status == reqwest::StatusCode::ACCEPTED {
        return Ok(None);
    }
    let text = res.text().await?;
    match serde_json::from_str::<Value>(&text) {
        // Une seule ligne, quelle que soit la mise en forme du serveur.
        Ok(v) => Ok(Some(v.to_string())),
        Err(_) => bail!("{status} : {}", text.trim()),
    }
}

/// Ce qu'on écrit à l'app : la réponse du serveur, ou une erreur JSON-RPC si la requête attendait
/// une réponse (une notification qui échoue ne reçoit rien).
fn answer(line: &str, reply: Result<Option<String>>) -> Option<String> {
    match reply {
        Ok(text) => text,
        Err(e) => {
            let id = serde_json::from_str::<Value>(line).ok()?.get("id")?.clone();
            Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": format!("{e:#}")}}).to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::AppState;
    use crate::types::Settings;
    use std::sync::Arc;
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn relays_requests_and_keeps_the_mcp_session() {
        let dir = std::env::temp_dir().join(format!("willy-bridge-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = Arc::new(AppState::new(Store::open(&dir.join("test.db")).unwrap(), dir.clone()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let stop = CancellationToken::new();
        tokio::spawn(super::super::server::serve(listener, state.clone(), stop.clone()));
        let token = super::super::token(&state).unwrap();
        let http = reqwest::Client::new();
        let mut session = None;

        let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"clientInfo":{"name":"claude-ai"}}}"#;
        let reply = relay(&http, &url, &token, init, &mut session).await.unwrap().unwrap();
        assert!(!reply.contains('\n'));
        assert_eq!(serde_json::from_str::<Value>(&reply).unwrap()["id"], 1);
        assert!(session.is_some(), "l'id de session MCP est gardé pour la suite");

        let notified = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
        assert_eq!(relay(&http, &url, &token, notified, &mut session).await.unwrap(), None);

        let list = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#;
        let tools: Value = serde_json::from_str(&relay(&http, &url, &token, list, &mut session).await.unwrap().unwrap()).unwrap();
        assert!(tools["result"]["tools"].as_array().is_some_and(|t| !t.is_empty()));

        let refused = relay(&http, &url, "mauvais", list, &mut session).await.unwrap_err();
        assert!(answer(list, Err(refused)).unwrap().contains("jeton"));
        stop.cancel();
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn errors_answer_requests_but_not_notifications() {
        let req = r#"{"jsonrpc":"2.0","id":"a","method":"tools/list"}"#;
        let err: Value = serde_json::from_str(&answer(req, Err(anyhow!("Willy ne répond pas"))).unwrap()).unwrap();
        assert_eq!((err["id"].as_str(), err["error"]["message"].as_str()), (Some("a"), Some("Willy ne répond pas")));
        assert_eq!(answer(r#"{"jsonrpc":"2.0","method":"x"}"#, Err(anyhow!("non"))), None);
        assert_eq!(answer("pas du json", Err(anyhow!("non"))), None);
    }

    #[test]
    fn a_disabled_server_is_explained() {
        let dir = std::env::temp_dir().join(format!("willy-bridge-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("test.db")).unwrap();
        store.save_settings(&Settings { supervise_enabled: false, ..store.settings().unwrap() }).unwrap();
        assert!(target(&store).unwrap_err().to_string().contains("Réglages → Pilotage"));
        store.save_settings(&Settings { supervise_enabled: true, ..store.settings().unwrap() }).unwrap();
        assert!(target(&store).unwrap_err().to_string().contains("jeton"));
        store.kv_set(super::super::TOKEN_KEY, "abc").unwrap();
        assert_eq!(target(&store).unwrap().1, "abc");
        std::fs::remove_dir_all(dir).ok();
    }
}
