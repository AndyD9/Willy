//! Serveurs lancés par l'agent (`server_start`) : la barre au-dessus de la zone de saisie les
//! liste, et l'utilisateur peut les arrêter.

use super::{e, S};
use crate::servers::ServerInfo;

#[tauri::command]
pub(crate) fn list_servers(state: S, session_id: String) -> Vec<ServerInfo> {
    state.servers.list(&session_id)
}

#[tauri::command]
pub(crate) async fn stop_server(state: S<'_>, session_id: String, name: String) -> Result<(), String> {
    let notify = state.inner().servers_notify(&session_id);
    state.servers.stop(&session_id, &name, &notify).await.map(|_| ()).map_err(e)
}
