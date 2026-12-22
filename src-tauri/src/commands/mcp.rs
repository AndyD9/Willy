//! Connecteurs (serveurs MCP) d'un projet : état, relance, ajout, retrait, connexion OAuth.

use super::{S, e};
use crate::mcp;
use crate::state::AppState;
use serde::Serialize;
use std::path::PathBuf;

#[derive(Serialize)]
pub(crate) struct McpOverview {
    servers: Vec<mcp::ServerStatus>,
    /// La réponse de l'utilisateur pour les connecteurs que le projet apporte.
    trust: mcp::Trust,
    errors: Vec<String>,
    global_config: String,
    project_config: String,
    /// Adresse de retour à déclarer au service pour un client OAuth créé à la main.
    oauth_callback: String,
}

async fn mcp_overview(state: &AppState, project_id: &str) -> Result<McpOverview, String> {
    let home = home(state, project_id)?;
    let (servers, errors) = state.mcp.status(&home).await;
    Ok(McpOverview {
        trust: home.trust,
        servers,
        errors,
        global_config: mcp::global_config_path().display().to_string(),
        project_config: mcp::project_config_path(&home.root).display().to_string(),
        oauth_callback: format!("http://127.0.0.1:{}/callback", crate::app_id::DEFAULT_CALLBACK_PORT),
    })
}

/// État des serveurs MCP d'un projet ; `start` les lance s'ils ne tournent pas.
#[tauri::command]
pub(crate) async fn mcp_status(state: S<'_>, project_id: String, start: bool) -> Result<McpOverview, String> {
    if start {
        state.mcp.tools_for(&home(&state, &project_id)?).await;
    }
    mcp_overview(&state, &project_id).await
}

#[tauri::command]
pub(crate) async fn mcp_restart(state: S<'_>, project_id: String) -> Result<McpOverview, String> {
    let root = project_root(&state, &project_id)?;
    state.mcp.restart(&root).await;
    state.mcp.tools_for(&home(&state, &project_id)?).await;
    mcp_overview(&state, &project_id).await
}

/// Crée le fichier de configuration s'il n'existe pas et renvoie son chemin.
#[tauri::command]
pub(crate) fn mcp_config_file(state: S, project_id: Option<String>) -> Result<String, String> {
    let path = match project_id {
        Some(id) => mcp::project_config_path(&project_root(&state, &id)?),
        None => mcp::global_config_path(),
    };
    if !path.exists() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(e)?;
        }
        std::fs::write(&path, "{\n  \"mcpServers\": {}\n}\n").map_err(e)?;
    }
    Ok(path.display().to_string())
}

fn project_root(state: &AppState, project_id: &str) -> Result<PathBuf, String> {
    Ok(PathBuf::from(state.store.project(project_id).map_err(e)?.path))
}

fn home(state: &AppState, project_id: &str) -> Result<mcp::Home, String> {
    Ok(mcp::Home { root: project_root(state, project_id)?, trust: state.store.connector_trust(project_id).map_err(e)? })
}

/// Autorise ou refuse les connecteurs que le projet apporte : autorisés, ils sont lancés ; refusés, ils
/// sont arrêtés.
#[tauri::command]
pub(crate) async fn mcp_trust(state: S<'_>, project_id: String, allow: bool) -> Result<McpOverview, String> {
    state.store.trust_connectors(&project_id, allow).map_err(e)?;
    state.mcp.tools_for(&home(&state, &project_id)?).await;
    mcp_overview(&state, &project_id).await
}

/// Ajoute un connecteur au fichier global, ou au `.mcp.json` du projet (`global` faux), puis le lance.
/// `token` (jeton d'accès) et `client_secret` (client OAuth) vont dans le trousseau, pas dans le fichier.
#[tauri::command]
pub(crate) async fn mcp_add(
    state: S<'_>,
    project_id: String,
    global: bool,
    name: String,
    server: serde_json::Value,
    token: Option<String>,
    client_secret: Option<String>,
) -> Result<McpOverview, String> {
    let root = project_root(&state, &project_id)?;
    // Le premier connecteur du projet, ajouté ici par l'utilisateur : il vient de dire oui. S'il y en
    // avait déjà, la question porte aussi sur eux, et reste posée.
    let first = !global && mcp::brought_by(&root).is_empty();
    let path = if global { mcp::global_config_path() } else { mcp::project_config_path(&root) };
    mcp::add_server_with_secrets(&path, &name, &server, token.as_deref(), client_secret.as_deref()).map_err(e)?;
    if first {
        state.store.trust_connectors(&project_id, true).map_err(e)?;
    }
    state.mcp.tools_for(&home(&state, &project_id)?).await;
    mcp_overview(&state, &project_id).await
}

#[tauri::command]
pub(crate) async fn mcp_remove(state: S<'_>, project_id: String, name: String) -> Result<McpOverview, String> {
    let root = project_root(&state, &project_id)?;
    state.mcp.remove(&root, &name).await.map_err(e)?;
    mcp_overview(&state, &project_id).await
}

/// Ouvre le navigateur pour se connecter à un serveur distant, attend le retour, puis relance
/// le serveur. Ne rend la main qu'une fois la connexion faite, refusée ou annulée.
#[tauri::command]
pub(crate) async fn mcp_login(state: S<'_>, project_id: String, name: String) -> Result<McpOverview, String> {
    let root = project_root(&state, &project_id)?;
    let open = |url: &str| {
        tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| anyhow::anyhow!("impossible d'ouvrir le navigateur : {e}"))
    };
    state.mcp.login(&root, &name, open).await.map_err(e)?;
    state.mcp.tools_for(&home(&state, &project_id)?).await;
    mcp_overview(&state, &project_id).await
}

#[tauri::command]
pub(crate) fn mcp_login_cancel(state: S) {
    state.mcp.cancel_login();
}

#[tauri::command]
pub(crate) async fn mcp_logout(state: S<'_>, project_id: String, name: String) -> Result<McpOverview, String> {
    let root = project_root(&state, &project_id)?;
    state.mcp.logout(&root, &name).await.map_err(e)?;
    state.mcp.tools_for(&home(&state, &project_id)?).await;
    mcp_overview(&state, &project_id).await
}

/// Saisit sur ce poste un secret que la configuration du connecteur désigne (`${secret:id}`).
#[tauri::command]
pub(crate) async fn mcp_set_secret(
    state: S<'_>,
    project_id: String,
    name: String,
    id: String,
    value: String,
) -> Result<McpOverview, String> {
    let root = project_root(&state, &project_id)?;
    state.mcp.set_secret(&root, &name, &id, &value).await.map_err(e)?;
    state.mcp.tools_for(&home(&state, &project_id)?).await;
    mcp_overview(&state, &project_id).await
}

/// Déplace dans le trousseau les secrets écrits en clair dans la configuration du connecteur.
#[tauri::command]
pub(crate) async fn mcp_protect(state: S<'_>, project_id: String, name: String) -> Result<McpOverview, String> {
    let root = project_root(&state, &project_id)?;
    state.mcp.protect(&root, &name).await.map_err(e)?;
    mcp_overview(&state, &project_id).await
}
