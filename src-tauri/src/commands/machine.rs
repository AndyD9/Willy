//! La machine de l'Assistant : état, préparation, démarrage, arrêt (voir `machine.rs`).

use super::{S, e};
use crate::machine::guest::Stats;
use crate::machine::network;
use crate::machine::snapshots::{self, Snapshot};
use crate::machine::{Config, Machine, Paths, Status};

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

/// Ouvre la fenêtre de l'écran de la machine, en direct.
#[tauri::command]
pub(crate) fn machine_show_screen(state: S) -> Result<(), String> {
    state.machine.show_screen().map_err(e)?;
    state.signal("machine", "");
    Ok(())
}

/// L'utilisateur prend la main : l'écran s'ouvre et transmet son clavier et sa souris.
#[tauri::command]
pub(crate) fn machine_take_control(state: S) -> Result<(), String> {
    state.machine.take_control_on_screen().map_err(e)?;
    state.signal("machine", "");
    Ok(())
}

/// L'utilisateur rend la main, avec ce qu'il a fait pour l'agent (peut être vide).
#[tauri::command]
pub(crate) fn machine_give_back(state: S, note: String) {
    state.machine.give_back_on_screen(&note);
    state.signal("machine", "");
}

#[tauri::command]
pub(crate) async fn machine_stats(state: S<'_>) -> Result<Stats, String> {
    state.machine.stats().await.map_err(e)
}

#[tauri::command]
pub(crate) async fn machine_snapshot(state: S<'_>) -> Result<Snapshot, String> {
    Machine::snapshot(&state).await.map_err(e)
}

/// Ramène la machine à un instantané (elle est éteinte d'abord) ; l'interface a demandé
/// confirmation.
#[tauri::command]
pub(crate) async fn machine_restore(state: S<'_>, id: String) -> Result<(), String> {
    Machine::restore(&state, &id).await.map_err(e)
}

#[tauri::command]
pub(crate) fn machine_delete_snapshot(state: S, id: String) -> Result<(), String> {
    snapshots::delete(&Paths::new(&state.data_dir).dir, &id).map_err(e)?;
    state.signal("machine", "");
    Ok(())
}

/// Branche ou coupe Internet dans la machine.
#[tauri::command]
pub(crate) fn machine_set_internet(state: S, on: bool) -> Result<(), String> {
    state.machine.set_internet(&state.data_dir, on).map_err(e)?;
    state.signal("machine", "");
    Ok(())
}

/// Le journal du réseau des `hours` dernières heures, avec le titre des conversations.
#[tauri::command]
pub(crate) fn machine_network(state: S, hours: u64) -> Vec<network::Row> {
    let since = crate::clock::now_secs().saturating_sub(hours * 3600);
    let mut rows = network::summary(&Paths::new(&state.data_dir).dir, since);
    let mut titles = std::collections::HashMap::new();
    for row in &mut rows {
        if let Some(id) = &row.session {
            row.title = titles.entry(id.clone()).or_insert_with(|| state.store.session(id).ok().map(|s| s.title)).clone();
        }
    }
    rows
}

/// Donne un dossier du Mac à la machine, ou change ses droits.
#[tauri::command]
pub(crate) fn machine_share_folder(state: S, path: String, write: bool) -> Result<(), String> {
    state.machine.share_folder(&state.data_dir, &path, write).map_err(e)?;
    state.signal("machine", "");
    Ok(())
}

/// Retire un dossier du Mac de la machine.
#[tauri::command]
pub(crate) fn machine_unshare_folder(state: S, name: String) -> Result<(), String> {
    state.machine.unshare_folder(&state.data_dir, &name).map_err(e)?;
    state.signal("machine", "");
    Ok(())
}
