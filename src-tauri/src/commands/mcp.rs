//! Serveurs MCP d'un projet : état, relance, fichiers de configuration.

use super::{e, S};
use crate::mcp;
use crate::state::AppState;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Serialize)]
pub(crate) struct McpOverview {
    servers: Vec<mcp::ServerStatus>,
    errors: Vec<String>,
    global_config: String,
    project_config: String,
}

async fn mcp_overview(state: &AppState, root: &Path) -> McpOverview {
    let (servers, errors) = state.mcp.status(root).await;
    McpOverview {
        servers,
        errors,
        global_config: mcp::global_config_path().display().to_string(),
        project_config: root.join(".mcp.json").display().to_string(),
    }
}

/// État des serveurs MCP d'un projet ; `start` les lance s'ils ne tournent pas.
#[tauri::command]
pub(crate) async fn mcp_status(state: S<'_>, project_id: String, start: bool) -> Result<McpOverview, String> {
    let root = PathBuf::from(state.store.project(&project_id).map_err(e)?.path);
    if start {
        state.mcp.tools_for(&root).await;
    }
    Ok(mcp_overview(&state, &root).await)
}

#[tauri::command]
pub(crate) async fn mcp_restart(state: S<'_>, project_id: String) -> Result<McpOverview, String> {
    let root = PathBuf::from(state.store.project(&project_id).map_err(e)?.path);
    state.mcp.restart(&root).await;
    state.mcp.tools_for(&root).await;
    Ok(mcp_overview(&state, &root).await)
}

/// Crée le fichier de configuration s'il n'existe pas et renvoie son chemin.
#[tauri::command]
pub(crate) fn mcp_config_file(state: S, project_id: Option<String>) -> Result<String, String> {
    let path = match project_id {
        Some(id) => PathBuf::from(state.store.project(&id).map_err(e)?.path).join(".mcp.json"),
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
