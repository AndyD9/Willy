//! Téléphones reliés à ce Mac (voir `remote/`) : en ajouter un, répondre à sa demande, le retirer.

use super::{S, e};
use crate::remote;

#[tauri::command]
pub(crate) fn phones_info(state: S) -> Result<remote::Info, String> {
    remote::info(&state).map_err(e)
}

/// Prépare l'ajout d'un téléphone : le QR code à montrer, valable deux minutes et une seule fois.
#[tauri::command]
pub(crate) async fn phone_invite(state: S<'_>) -> Result<remote::Invite, String> {
    remote::invite(&state).await.map_err(e)
}

#[tauri::command]
pub(crate) async fn phone_invite_cancel(state: S<'_>) -> Result<(), String> {
    remote::cancel_invite(&state).await;
    Ok(())
}

/// Répond au téléphone qui a lu le QR code. `key` : celui qui est affiché, pas un autre.
#[tauri::command]
pub(crate) fn phone_answer(state: S, key: String, accept: bool) {
    remote::answer(&state, &key, accept);
}

/// Retire un téléphone et coupe sa liaison.
#[tauri::command]
pub(crate) async fn phone_remove(state: S<'_>, key: String) -> Result<(), String> {
    remote::remove(&state, &key).await.map_err(e)
}
