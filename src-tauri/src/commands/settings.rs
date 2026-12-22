//! Réglages et serveurs de modèles.

use super::{S, e};
use crate::llm;
use crate::types::*;

#[tauri::command]
pub(crate) fn get_settings(state: S) -> Result<Settings, String> {
    state.store.settings().map_err(e)
}

#[tauri::command]
pub(crate) async fn save_settings(state: S<'_>, settings: Settings) -> Result<(), String> {
    state.store.save_settings(&settings).map_err(e)?;
    // Une clé saisie vient d'être rangée : les clients relisent les réglages, où il n'en reste que la référence.
    if settings.servers.iter().any(|s| !s.api_key.is_empty()) {
        state.signal("settings", "");
    }
    // Le serveur du superviseur suit les réglages (activé, port).
    crate::supervise::apply(&state).await;
    state.awake.set(settings.keep_awake).map_err(|err| format!("impossible de changer la veille du Mac : {err}"))
}

#[tauri::command]
pub(crate) async fn list_models(state: S<'_>, server: Server) -> Result<Vec<String>, String> {
    let server = state.store.with_key(server).map_err(e)?;
    llm::list_models(&state.http, &server).await.map_err(e)
}

#[tauri::command]
pub(crate) async fn server_info(state: S<'_>, server: Server, model: Option<String>) -> Result<llm::ServerInfo, String> {
    let server = state.store.with_key(server).map_err(e)?;
    Ok(llm::server_info(&state.http, &server, model.as_deref().unwrap_or(""), true).await)
}

/// Pose une vraie question au modèle pour savoir s'il appelle des outils : son serveur ne le dit pas.
#[tauri::command]
pub(crate) async fn try_tools(state: S<'_>, server: Server, model: String) -> Result<bool, String> {
    let server = state.store.with_key(server).map_err(e)?;
    llm::try_tools(&state.http, &server, &model).await.map_err(e)
}
