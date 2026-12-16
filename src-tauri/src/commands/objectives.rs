//! Les objectifs de l'Assistant et sa mémoire (voir `objectives.rs`).

use super::{S, e};
use crate::objectives::{self, Objective, State};
use crate::types::Session;

#[tauri::command]
pub(crate) fn objectives_list(state: S) -> Vec<Objective> {
    state.objectives.list(&state.data_dir)
}

/// Crée un objectif : une conversation de l'Assistant, dont le premier message est le but.
#[tauri::command]
pub(crate) fn objective_create(state: S, goal: String, budget_minutes: Option<u32>) -> Result<Session, String> {
    objectives::create(&state, &goal, budget_minutes).map_err(e)
}

/// Pause (plus de réveil), reprise, ou fini.
#[tauri::command]
pub(crate) fn objective_set_state(state: S, session_id: String, value: State) -> Result<(), String> {
    objectives::set_state(&state, &session_id, value).map_err(e)
}

#[tauri::command]
pub(crate) fn objective_set_budget(state: S, session_id: String, minutes: u32) -> Result<(), String> {
    state.objectives.update(&state.data_dir, &session_id, |o| o.budget_minutes = minutes.max(1)).map_err(e)?;
    state.signal("objectives", "");
    Ok(())
}

/// Réveille l'agent tout de suite ; le réveil prévu reste à son heure.
#[tauri::command]
pub(crate) fn objective_wake_now(state: S, session_id: String) -> Result<(), String> {
    objectives::wake_now(&state, &session_id).map_err(e)
}

/// L'utilisateur a vu l'objectif : son journal est lu jusqu'ici.
#[tauri::command]
pub(crate) fn objective_seen(state: S, session_id: String) {
    objectives::seen(&state, &session_id);
}

/// Arrêt d'urgence : objectifs en pause, tours de l'Assistant arrêtés, machine en pause.
#[tauri::command]
pub(crate) async fn objectives_stop_all(state: S<'_>) -> Result<(), String> {
    objectives::stop_all(&state).await.map_err(e)
}

/// Ouvre la mémoire de l'agent dans le Finder.
#[tauri::command]
pub(crate) fn memory_open(state: S) -> Result<(), String> {
    let dir = crate::machine::Paths::new(&state.data_dir).memory();
    std::fs::create_dir_all(&dir).map_err(e)?;
    std::process::Command::new("open").arg(&dir).spawn().map_err(e)?;
    Ok(())
}
