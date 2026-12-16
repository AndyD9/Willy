//! Ce que Willy règle sur le poste lui-même : s'ouvrir à la connexion, l'empêcher de dormir.

use serde::Serialize;
use tauri::AppHandle;
use tauri_plugin_autostart::ManagerExt;

#[derive(Serialize)]
pub(crate) struct SystemStatus {
    /// Willy s'ouvre à la connexion. Absent pour une version de développement, dont le programme
    /// change de place : rien à inscrire.
    open_at_login: Option<bool>,
    /// Willy sait garder ce poste éveillé (réglage `keep_awake`, voir `awake.rs`).
    can_keep_awake: bool,
}

/// L'inscription est lue sur le système, pas dans les réglages : elle peut être retirée ailleurs.
#[tauri::command]
pub(crate) fn system_status(app: AppHandle) -> SystemStatus {
    let open_at_login = if cfg!(debug_assertions) { None } else { app.autolaunch().is_enabled().ok() };
    SystemStatus { open_at_login, can_keep_awake: cfg!(target_os = "macos") }
}

#[tauri::command]
pub(crate) fn set_open_at_login(app: AppHandle, on: bool) -> Result<(), String> {
    if cfg!(debug_assertions) {
        return Err("Une version de développement ne s'ouvre pas à la connexion.".into());
    }
    let login = app.autolaunch();
    if on { login.enable() } else { login.disable() }.map_err(super::e)
}
