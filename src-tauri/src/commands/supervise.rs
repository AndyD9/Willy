//! Pilotage par un agent CLI : réglages du serveur MCP, reprise en main d'une session.

use super::{e, S};
use crate::supervise;

#[tauri::command]
pub(crate) fn supervise_info(state: S) -> Result<supervise::Info, String> {
    supervise::info(&state).map_err(e)
}

/// Nouveau jeton : les agents CLI déjà configurés devront reprendre la commande des réglages.
#[tauri::command]
pub(crate) fn supervise_new_token(state: S) -> Result<supervise::Info, String> {
    supervise::new_token(&state).map_err(e)?;
    supervise::info(&state).map_err(e)
}

/// `active` = false : l'utilisateur reprend la main, le superviseur ne peut plus agir sur la
/// session. `true` : il la lui rend.
#[tauri::command]
pub(crate) fn set_supervision(state: S, session_id: String, active: bool) -> Result<(), String> {
    supervise::set_active(&state, &session_id, active).map_err(e)
}
