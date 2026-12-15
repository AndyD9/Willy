//! La machine de WillyAgent : état, préparation, démarrage, arrêt (voir `machine.rs`).

use super::{S, e};
use crate::machine::{Config, Machine, Status};

#[tauri::command]
pub(crate) fn machine_status(state: S) -> Status {
    state.machine.status(&state.data_dir)
}

#[tauri::command]
pub(crate) fn machine_prepare(state: S) -> Result<(), String> {
    Machine::prepare(&state).map_err(e)
}

#[tauri::command]
pub(crate) fn machine_cancel_prepare(state: S) {
    state.machine.cancel_prepare();
}

#[tauri::command]
pub(crate) async fn machine_start(state: S<'_>) -> Result<(), String> {
    Machine::start(&state).await.map_err(e)
}

#[tauri::command]
pub(crate) async fn machine_stop(state: S<'_>) -> Result<(), String> {
    Machine::stop(&state).await.map_err(e)
}

#[tauri::command]
pub(crate) async fn machine_pause(state: S<'_>) -> Result<(), String> {
    Machine::pause(&state).await.map_err(e)
}

#[tauri::command]
pub(crate) async fn machine_resume(state: S<'_>) -> Result<(), String> {
    Machine::resume(&state).await.map_err(e)
}

/// Supprime la machine ; l'interface a demandé confirmation.
#[tauri::command]
pub(crate) async fn machine_delete(state: S<'_>) -> Result<(), String> {
    Machine::delete(&state).await.map_err(e)
}

#[tauri::command]
pub(crate) fn machine_set_resources(state: S, cpus: u32, memory_gb: u32) -> Result<Config, String> {
    let config = state.machine.set_resources(&state.data_dir, cpus, memory_gb).map_err(e)?;
    state.signal("machine", "");
    Ok(config)
}

/// Ouvre le dossier d'échange dans le Finder (créé au besoin).
#[tauri::command]
pub(crate) fn machine_open_exchange() -> Result<(), String> {
    let dir = crate::machine::exchange_dir();
    std::fs::create_dir_all(&dir).map_err(e)?;
    std::process::Command::new("open").arg(&dir).spawn().map_err(e)?;
    Ok(())
}
