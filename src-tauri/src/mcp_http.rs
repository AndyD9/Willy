//! Les outils que Willy donne à un agent CLI : un serveur MCP « Streamable HTTP », réponses JSON simples
//! (pas de flux SSE). Chaque requête JSON-RPC est un POST sur `/mcp`, sa réponse le corps de la
//! réponse HTTP. N'écoute que sur 127.0.0.1, exige un jeton et refuse les pages web d'un autre site
//! (en-tête `Origin`).
//!
//! Il y en a deux (`Desk`) : celui d'un agent qui pilote Willy (`supervise/`), et celui des bots d'un
//! salon (`room.rs`).

use crate::state::AppState;
use anyhow::Result;
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde_json::{Value, json};
use std::future::Future;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// Version du protocole proposée si le client n'en demande pas.
const PROTOCOL_VERSION: &str = "2025-06-18";
pub const SESSION_HEADER: &str = "mcp-session-id";

/// Ce qu'un serveur propose, et à qui.
pub trait Desk: Send + Sync + 'static {
    /// Celui qui appelle, reconnu à son jeton.
    type Caller: Send;
    const INSTRUCTIONS: &'static str;

    fn caller(state: &AppState, token: &str) -> Option<Self::Caller>;
    /// Un client se présente par son nom : l'id de sa session MCP, qu'il rappellera à chaque requête.
    fn opened(_state: &AppState, _client: &str) -> Option<String> {
        None
    }
    fn tools(state: &AppState, caller: &Self::Caller) -> Value;
    /// `session` : voir `opened`.
    fn call(
        state: &Arc<AppState>,
        caller: Self::Caller,
        session: Option<&str>,
        tool: &str,
        args: &Value,
    ) -> impl Future<Output = Result<String>> + Send;
}

pub async fn serve<D: Desk>(listener: tokio::net::TcpListener, state: Arc<AppState>, stop: CancellationToken) {
    let app = Router::new().route("/mcp", post(handle::<D>).get(no_stream).delete(no_stream)).with_state(state);
    let _ = axum::serve(listener, app).with_graceful_shutdown(stop.cancelled_owned()).await;
}

/// Pas de flux d'événements du serveur vers le client.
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

fn bearer(headers: &HeaderMap) -> &str {
    let given = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok());
    given.and_then(|v| v.strip_prefix("Bearer ")).unwrap_or("").trim()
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

async fn handle<D: Desk>(State(state): State<Arc<AppState>>, headers: HeaderMap, body: Bytes) -> Response {
    if !local_origin(&headers) {
        return (StatusCode::FORBIDDEN, "origine refusée").into_response();
    }
    let Some(caller) = D::caller(&state, bearer(&headers)) else {
        return (StatusCode::UNAUTHORIZED, "jeton manquant ou invalide").into_response();
    };
    let Ok(req) = serde_json::from_slice::<Value>(&body) else {
        return json_response(StatusCode::BAD_REQUEST, rpc_error(Value::Null, -32700, "JSON invalide"), None);
    };
    if req.is_array() {
        return json_response(StatusCode::OK, rpc_error(Value::Null, -32600, "requêtes groupées non prises en charge"), None);
    }
    let method = req["method"].as_str().unwrap_or("");
    // Une notification (sans id) n'attend pas de réponse.
    let Some(id) = req.get("id").cloned() else { return StatusCode::ACCEPTED.into_response() };
    let session = headers.get(SESSION_HEADER).and_then(|v| v.to_str().ok());
    let params = &req["params"];
    let answer = |result: Value, session: Option<String>| {
        json_response(StatusCode::OK, json!({"jsonrpc": "2.0", "id": id, "result": result}), session)
    };
    match method {
        "initialize" => {
            let opened = D::opened(&state, params["clientInfo"]["name"].as_str().unwrap_or(""));
            let version = params["protocolVersion"].as_str().unwrap_or(PROTOCOL_VERSION);
            let result = json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "willy", "version": env!("CARGO_PKG_VERSION")},
                "instructions": D::INSTRUCTIONS,
            });
            answer(result, opened)
        }
        "ping" => answer(json!({}), None),
        "tools/list" => answer(json!({"tools": D::tools(&state, &caller)}), None),
        "tools/call" => {
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let (text, is_error) = match D::call(&state, caller, session, params["name"].as_str().unwrap_or(""), &args).await {
                Ok(text) => (text, false),
                Err(e) => (format!("{e:#}"), true),
            };
            answer(json!({"content": [{"type": "text", "text": text}], "isError": is_error}), None)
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
}
