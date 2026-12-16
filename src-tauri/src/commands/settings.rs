//! Réglages et serveurs de modèles.

use super::{e, S};
use crate::llm;
use crate::types::*;

#[tauri::command]
pub(crate) fn get_settings(state: S) -> Result<Settings, String> {
    state.store.settings().map_err(e)
}

#[tauri::command]
pub(crate) async fn save_settings(state: S<'_>, settings: Settings) -> Result<(), String> {
    state.store.save_settings(&settings).map_err(e)?;
    // Le serveur du superviseur suit les réglages (activé, port).
    crate::supervise::apply(&state).await;
    state.awake.set(settings.keep_awake).map_err(|err| format!("impossible de changer la veille du Mac : {err}"))
}

#[tauri::command]
pub(crate) async fn list_models(state: S<'_>, server: Server) -> Result<Vec<String>, String> {
    llm::list_models(&state.http, &server).await.map_err(e)
}

#[tauri::command]
pub(crate) async fn server_info(state: S<'_>, server: Server, model: Option<String>) -> Result<llm::ServerInfo, String> {
    Ok(llm::server_info(&state.http, &server, model.as_deref().unwrap_or(""), true).await)
}
