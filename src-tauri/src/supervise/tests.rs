//! Bout en bout : un client HTTP pilote une session contre le faux serveur de modèles.

use super::server;
use crate::mock_llm::{MockLlm, Reply};
use crate::state::AppState;
use crate::store::Store;
use crate::types::*;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

struct Harness {
    state: Arc<AppState>,
    url: String,
    token: String,
    http: reqwest::Client,
    mcp_session: Option<String>,
    dir: PathBuf,
    stop: CancellationToken,
}

impl Harness {
    async fn start(mock: &MockLlm) -> Harness {
        let dir = std::env::temp_dir().join(format!("willy-sup-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("test.db")).unwrap();
        store.add_project(dir.to_str().unwrap()).unwrap();
        store.save_settings(&Settings::single("openai", &mock.url, "mock", 32768)).unwrap();
        let state = Arc::new(AppState::new(store, dir.clone()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let stop = CancellationToken::new();
        tokio::spawn(server::serve(listener, state.clone(), stop.clone()));
        let token = super::token(&state).unwrap();
        Harness { state, url, token, http: reqwest::Client::new(), mcp_session: None, dir, stop }
    }

    async fn post(&self, body: Value, token: Option<&str>, origin: Option<&str>) -> reqwest::Response {
        let mut req = self.http.post(&self.url).json(&body);
        if let Some(t) = token {
            req = req.bearer_auth(t);
        }
        if let Some(o) = origin {
            req = req.header("Origin", o);
        }
        if let Some(s) = &self.mcp_session {
            req = req.header("Mcp-Session-Id", s);
        }
        req.send().await.unwrap()
    }

    async fn rpc(&mut self, method: &str, params: Value) -> Value {
        let res = self.post(json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}), Some(&self.token.clone()), None).await;
        assert_eq!(res.status(), 200);
        if let Some(s) = res.headers().get("mcp-session-id") {
            self.mcp_session = Some(s.to_str().unwrap().to_string());
        }
        res.json().await.unwrap()
    }

    /// Appelle un outil ; renvoie son texte et s'il s'agit d'une erreur.
    async fn tool(&mut self, name: &str, args: Value) -> (String, bool) {
        let v = self.rpc("tools/call", json!({"name": name, "arguments": args})).await;
        let r = &v["result"];
        (r["content"][0]["text"].as_str().unwrap_or("").to_string(), r["isError"] == json!(true))
    }

    /// `willy_wait` jusqu'à voir `needle` (ou abandon) ; renvoie tout ce qui a été lu.
    async fn wait_for(&mut self, session: &str, since: &mut u64, needle: &str) -> String {
        let mut seen = String::new();
        for _ in 0..10 {
            let (text, err) = self.tool("willy_wait", json!({"session": session, "since": *since, "timeout": 10})).await;
            assert!(!err, "{text}");
            *since = text.split("next: ").nth(1).and_then(|s| s.split_whitespace().next()).unwrap().parse().unwrap();
            seen.push_str(&text);
            if text.contains(needle) {
                return seen;
            }
        }
        panic!("« {needle} » jamais vu :\n{seen}");
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        self.stop.cancel();
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> &'a str {
    let rest = text.split(start).nth(1).unwrap_or_else(|| panic!("« {start} » absent de : {text}"));
    rest.split(end).next().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cli_agent_starts_watches_steers_and_refuses() {
    let mock = MockLlm::start(|_req, n| match n {
        0 => Reply::call("bash", json!({"command": "rm -rf build"})),
        _ => Reply::text("Fini."),
    })
    .await;
    let mut h = Harness::start(&mock).await;

    let init = h.rpc("initialize", json!({"protocolVersion": "2025-06-18", "clientInfo": {"name": "test-cli"}})).await;
    assert_eq!(init["result"]["serverInfo"]["name"], "willy");
    assert!(h.mcp_session.is_some(), "le serveur donne un id de session MCP");
    let tools = h.rpc("tools/list", json!({})).await;
    let names: Vec<&str> = tools["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"willy_start") && names.contains(&"willy_wait") && names.contains(&"willy_permission"));

    let project = h.state.store.projects().unwrap()[0].name.clone();
    let (started, err) = h.tool("willy_start", json!({"project": project, "task": "Nettoie le dossier build."})).await;
    assert!(!err, "{started}");
    let session = between(&started, "Session ", " started").to_string();
    assert_eq!(h.state.store.session(&session).unwrap().permission_mode.as_deref(), Some("auto"));

    // Le modèle veut lancer une commande : en mode auto, elle attend une réponse.
    let mut since = 1;
    let seen = h.wait_for(&session, &mut since, "PERMISSION REQUEST").await;
    assert!(seen.contains("supervisor (test-cli): Nettoie le dossier build."), "{seen}");
    assert!(seen.contains("rm -rf build"), "{seen}");
    let request = between(&seen, "PERMISSION REQUEST ", " (").to_string();

    // Recadrage pendant le tour, puis refus motivé.
    let (queued, _) = h.tool("willy_send", json!({"session": session, "message": "Ne supprime rien, liste seulement."})).await;
    assert!(queued.starts_with("Queued"), "{queued}");
    let (answered, err) =
        h.tool("willy_permission", json!({"session": session, "request_id": request, "decision": "deny", "reason": "pas de rm, utilise ls"})).await;
    assert!(!err, "{answered}");
    let seen = h.wait_for(&session, &mut since, "turn ended").await;
    assert!(seen.contains("permission") && seen.contains("denied"), "{seen}");
    assert!(seen.contains("supervisor (test-cli): Ne supprime rien"), "{seen}");
    assert!(seen.contains("model: Fini."), "{seen}");

    // Le modèle a reçu la raison du refus, puis le recadrage, avant sa deuxième réponse.
    let second = mock.requests.lock().unwrap()[1].clone();
    let msgs = second["messages"].as_array().unwrap();
    let tool = msgs.iter().find(|m| m["role"] == "tool").unwrap();
    assert!(tool["content"].as_str().unwrap().contains("refused by the supervisor (test-cli): pas de rm, utilise ls"), "{tool}");
    let last = msgs.last().unwrap();
    assert_eq!(last["role"], "user");
    assert_eq!(last["content"], "[Supervisor] Ne supprime rien, liste seulement.");
    // Et le prompt système le prévient qu'un superviseur suit la session.
    assert!(msgs[0]["content"].as_str().unwrap().contains("A supervisor agent oversees this session"));

    // Enregistrés comme messages du superviseur.
    let stored = h.state.store.all_messages(&session).unwrap();
    assert_eq!(stored.iter().filter(|m| m.message.origin.as_deref() == Some("test-cli")).count(), 2);

    // Session au repos : un message lance un nouveau tour.
    let (sent, _) = h.tool("willy_send", json!({"session": session, "message": "Résume."})).await;
    assert!(sent.starts_with("Sent"), "{sent}");
    h.wait_for(&session, &mut since, "turn ended").await;
    assert_eq!(mock.requests.lock().unwrap().len(), 3);

    // L'utilisateur reprend la main : le superviseur ne peut plus rien.
    super::set_active(&h.state, &session, false).unwrap();
    assert!(h.state.store.session(&session).unwrap().supervision_off, "enregistré : tient après un redémarrage");
    let (refused, err) = h.tool("willy_send", json!({"session": session, "message": "Encore."})).await;
    assert!(err && refused.contains("took this session back"), "{refused}");
}

#[tokio::test(flavor = "multi_thread")]
async fn requests_without_the_token_or_from_a_web_page_are_refused() {
    let mock = MockLlm::start(|_req, _n| Reply::text("—")).await;
    let h = Harness::start(&mock).await;
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    assert_eq!(h.post(ping.clone(), None, None).await.status(), 401);
    assert_eq!(h.post(ping.clone(), Some("mauvais"), None).await.status(), 401);
    assert_eq!(h.post(ping.clone(), Some(&h.token), Some("https://evil.example")).await.status(), 403);
    assert_eq!(h.post(ping.clone(), Some(&h.token), Some("http://localhost:1420")).await.status(), 200);
    // Un nouveau jeton remplace l'ancien.
    let fresh = super::new_token(&h.state).unwrap();
    assert_eq!(h.post(ping.clone(), Some(&h.token), None).await.status(), 401);
    assert_eq!(h.post(ping, Some(&fresh), None).await.status(), 200);
}
