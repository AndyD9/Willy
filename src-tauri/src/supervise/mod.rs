//! Pilotage de Willy par un agent CLI (Claude Code, Codex, Gemini CLI…) : un serveur MCP local
//! lui permet de lancer une session, de regarder ce que fait le modèle local, de le recadrer et
//! de répondre aux demandes d'autorisation. Voir docs/PLAN-superviseur.md.
//!
//! - `journal.rs` : événements de chaque session, condensés pour le superviseur ;
//! - `server.rs` : le jeton et les clients, sur le serveur de `mcp_http.rs` ;
//! - `tools.rs` : les outils `willy_*`, dont se sert aussi le superviseur d'un salon (`room/overseer.rs`) ;
//! - `bridge.rs` : `willy mcp`, le même serveur en stdio pour les apps qui lancent leurs serveurs.

pub mod bridge;
mod journal;
mod server;
#[cfg(test)]
mod tests;
pub mod tools;

pub use journal::Journal;

use crate::state::AppState;
use crate::types::*;
use anyhow::Result;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

const TOKEN_KEY: &str = "supervise_token";
const MAX_CLIENTS: usize = 256;

/// État du serveur : port d'écoute, erreur de démarrage, clients connus.
#[derive(Default)]
pub struct Service {
    running: Mutex<Option<Running>>,
    error: Mutex<Option<String>>,
    /// Id de session MCP (en-tête `Mcp-Session-Id`) → nom du client, pour signer ses messages.
    clients: Mutex<HashMap<String, String>>,
}

struct Running {
    port: u16,
    stop: CancellationToken,
}

impl Service {
    fn client_name(&self, mcp_session: Option<&str>) -> String {
        mcp_session
            .and_then(|id| self.clients.lock().unwrap().get(id).cloned())
            .unwrap_or_else(|| "agent CLI".into())
    }

    fn add_client(&self, raw_name: &str) -> String {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let mut clients = self.clients.lock().unwrap();
        // Une entrée par connexion d'un CLI : on repart de zéro de temps en temps plutôt que de
        // garder pour toujours celles des CLI fermés. Au pire, un message est signé « agent CLI ».
        if clients.len() >= MAX_CLIENTS {
            clients.clear();
        }
        clients.insert(id.clone(), display_name(raw_name));
        id
    }
}

/// Nom lisible d'un client MCP connu.
fn display_name(raw: &str) -> String {
    match raw {
        "claude-code" => "Claude Code".into(),
        n if n.starts_with("codex") => "Codex".into(),
        n if n.starts_with("gemini") => "Gemini CLI".into(),
        n if n.starts_with("opencode") => "OpenCode".into(),
        "" => "agent CLI".into(),
        n => n.into(),
    }
}

/// Jeton à présenter (`Authorization: Bearer …`), créé au premier besoin.
pub fn token(state: &AppState) -> Result<String> {
    if let Some(t) = state.store.kv_get(TOKEN_KEY)? {
        return Ok(t);
    }
    new_token(state)
}

pub fn new_token(state: &AppState) -> Result<String> {
    let t = crate::secrets::token();
    state.store.kv_set(TOKEN_KEY, &t)?;
    Ok(t)
}

async fn serve(listener: tokio::net::TcpListener, state: Arc<AppState>, stop: CancellationToken) {
    crate::mcp_http::serve::<server::Supervisor>(listener, state, stop).await
}

/// Démarre, redémarre ou arrête le serveur selon les réglages.
pub async fn apply(state: &Arc<AppState>) {
    let settings = state.store.settings().unwrap_or_default();
    let wanted = settings.supervise_enabled.then_some(settings.supervise_port);
    let current = state.supervise.running.lock().unwrap().as_ref().map(|r| r.port);
    if wanted == current {
        return;
    }
    if let Some(r) = state.supervise.running.lock().unwrap().take() {
        r.stop.cancel();
    }
    *state.supervise.error.lock().unwrap() = None;
    let Some(port) = wanted else { return };
    match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
        Ok(listener) => {
            let stop = CancellationToken::new();
            *state.supervise.running.lock().unwrap() = Some(Running { port, stop: stop.clone() });
            tokio::spawn(serve(listener, state.clone(), stop));
        }
        Err(e) => {
            *state.supervise.error.lock().unwrap() = Some(format!("port {port} indisponible : {e}"));
        }
    }
}

/// Ce que montrent les réglages.
#[derive(Serialize)]
pub struct Info {
    pub enabled: bool,
    pub port: u16,
    pub running: bool,
    pub error: Option<String>,
    pub token: String,
    pub url: String,
    /// Le programme de l'app, que les clients MCP lancent avec `mcp` (`bridge.rs`).
    pub exe: String,
}

pub fn info(state: &AppState) -> Result<Info> {
    let settings = state.store.settings()?;
    let port = settings.supervise_port;
    Ok(Info {
        enabled: settings.supervise_enabled,
        port,
        running: state.supervise.running.lock().unwrap().is_some(),
        error: state.supervise.error.lock().unwrap().clone(),
        token: token(state)?,
        url: format!("http://127.0.0.1:{port}/mcp"),
        exe: std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
    })
}

/// L'utilisateur reprend la main sur une session (`active` = false), ou la rend au superviseur.
pub fn set_active(state: &Arc<AppState>, session_id: &str, active: bool) -> Result<()> {
    state.store.set_supervision_off(session_id, !active)?;
    if !active {
        state.session(session_id, |s| s.steer.clear());
    }
    let session = state.store.session(session_id)?;
    if let Some(by) = session.supervisor {
        emit_supervision(state, session_id, by, active);
    }
    state.signal("sessions", &session.project_id);
    Ok(())
}

/// Qui pilote la session, et s'il le peut encore (l'utilisateur a pu reprendre la main).
#[derive(Serialize)]
pub struct Supervision {
    pub by: String,
    pub active: bool,
}

pub fn supervision_of(state: &AppState, session_id: &str) -> Option<Supervision> {
    let s = state.store.session(session_id).ok()?;
    s.supervisor.map(|by| Supervision { by, active: !s.supervision_off })
}

pub(super) fn emit_supervision(state: &Arc<AppState>, session_id: &str, by: String, active: bool) {
    (state.emitter())(EventEnvelope {
        session_id: session_id.to_string(),
        parent: None,
        bot: None,
        event: AgentEvent::Supervision { by, active },
    });
}
