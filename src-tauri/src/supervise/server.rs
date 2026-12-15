//! Serveur MCP « Streamable HTTP », réponses JSON simples (pas de flux SSE) : chaque requête
//! JSON-RPC est un POST sur `/mcp`, sa réponse le corps de la réponse HTTP. N'écoute que sur
//! 127.0.0.1, exige le jeton et refuse les pages web d'un autre site (en-tête `Origin`).

use super::tools;
use crate::state::AppState;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// Version du protocole proposée si le client n'en demande pas.
const PROTOCOL_VERSION: &str = "2025-06-18";
pub(super) const SESSION_HEADER: &str = "mcp-session-id";

const INSTRUCTIONS: &str = "Willy runs a local LLM as a coding agent. Use these tools to delegate work to it and supervise \
it: start a session with willy_start, follow it with willy_wait, correct it with willy_send, answer its permission \
requests with willy_permission (give a reason when you deny), and check the result with willy_changes. Give short, \
precise tasks one at a time. Do not do the work yourself: have the local model do it, then verify.";

pub async fn serve(listener: tokio::net::TcpListener, state: Arc<AppState>, stop: CancellationToken) {
    let app = Router::new().route("/mcp", post(handle).get(no_stream).delete(no_stream)).with_state(state);
    let _ = axum::serve(listener, app).with_graceful_shutdown(stop.cancelled_owned()).await;
}

/// Pas de flux d'événements du serveur vers le client : `willy_wait` sert à attendre.
async fn no_stream() -> StatusCode {
    StatusCode::METHOD_NOT_ALLOWED
}

/// Une page web ouverte dans un navigateur ne doit pas pouvoir appeler le serveur
/// (DNS rebinding) : seules les origines locales sont acceptées, et l'absence d'origine
/// (un client en ligne de commande n'en envoie pas).
fn local_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else { return true };
    let Some((_, rest)) = origin.split_once("://") else { return false };
    let host = match rest.strip_prefix('[') {
        Some(v6) => v6.split(']').next().map(|h| format!("[{h}]")).unwrap_or_default(),
        None => rest.split([':', '/']).next().unwrap_or("").to_string(),
    };
    matches!(host.as_str(), "127.0.0.1" | "localhost" | "[::1]")
}

/// Comparaison sans sortie anticipée, pour ne rien laisser deviner du jeton par le temps de réponse.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn authorized(state: &AppState, headers: &HeaderMap) -> bool {
    let Ok(token) = super::token(state) else { return false };
    let given = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    same(given.trim().as_bytes(), token.as_bytes())
}

fn json_response(status: StatusCode, body: Value, session: Option<String>) -> Response {
    let mut res = (status, [(header::CONTENT_TYPE, "application/json")], body.to_string()).into_response();
    if let Some(id) = session.and_then(|s| HeaderValue::from_str(&s).ok()) {
        res.headers_mut().insert(SESSION_HEADER, id);
    }
    res
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

async fn handle(State(state): State<Arc<AppState>>, headers: HeaderMap, body: Bytes) -> Response {
    if !local_origin(&headers) {
        return (StatusCode::FORBIDDEN, "origine refusée").into_response();
    }
    if !authorized(&state, &headers) {
        return (StatusCode::UNAUTHORIZED, "jeton manquant ou invalide").into_response();
    }
    let Ok(req) = serde_json::from_slice::<Value>(&body) else {
        return json_response(StatusCode::BAD_REQUEST, rpc_error(Value::Null, -32700, "JSON invalide"), None);
    };
    if req.is_array() {
        return json_response(StatusCode::OK, rpc_error(Value::Null, -32600, "requêtes groupées non prises en charge"), None);
    }
    let method = req["method"].as_str().unwrap_or("");
    // Une notification (sans id) n'attend pas de réponse.
    let Some(id) = req.get("id").cloned() else { return StatusCode::ACCEPTED.into_response() };
    let mcp_session = headers.get(SESSION_HEADER).and_then(|v| v.to_str().ok());
    let params = &req["params"];
    match method {
        "initialize" => {
            let name = params["clientInfo"]["name"].as_str().unwrap_or("");
            let session = state.supervise.add_client(name);
            let version = params["protocolVersion"].as_str().unwrap_or(PROTOCOL_VERSION);
            let result = json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "willy", "version": env!("CARGO_PKG_VERSION")},
                "instructions": INSTRUCTIONS,
            });
            json_response(StatusCode::OK, json!({"jsonrpc": "2.0", "id": id, "result": result}), Some(session))
        }
        "ping" => json_response(StatusCode::OK, json!({"jsonrpc": "2.0", "id": id, "result": {}}), None),
        "tools/list" => {
            json_response(StatusCode::OK, json!({"jsonrpc": "2.0", "id": id, "result": {"tools": tools::list()}}), None)
        }
        "tools/call" => {
            let client = state.supervise.client_name(mcp_session);
            let name = params["name"].as_str().unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let (text, is_error) = match tools::call(&state, &client, name, &args).await {
                Ok(text) => (text, false),
                Err(e) => (format!("{e:#}"), true),
            };
            let result = json!({"content": [{"type": "text", "text": text}], "isError": is_error});
            json_response(StatusCode::OK, json!({"jsonrpc": "2.0", "id": id, "result": result}), None)
        }
        _ => json_response(StatusCode::OK, rpc_error(id, -32601, &format!("méthode inconnue : {method}")), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_local_origins_are_accepted() {
        let with = |o: &str| {
            let mut h = HeaderMap::new();
            h.insert(header::ORIGIN, HeaderValue::from_str(o).unwrap());
            local_origin(&h)
        };
        assert!(local_origin(&HeaderMap::new()), "client en ligne de commande : pas d'origine");
        assert!(with("http://127.0.0.1:5173"));
        assert!(with("http://localhost"));
        assert!(with("http://[::1]:8080"));
        assert!(!with("https://evil.example"));
        assert!(!with("http://localhost.evil.example:80"));
        assert!(!with("null"));
    }

    #[test]
    fn token_comparison() {
        assert!(same(b"abc", b"abc"));
        assert!(!same(b"abc", b"abd"));
        assert!(!same(b"abc", b"abcd"));
    }
}
