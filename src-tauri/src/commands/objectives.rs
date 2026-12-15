//! Les objectifs de l'Assistant et sa mémoire (voir `objectives.rs`).

use super::{S, e};
use crate::clock::now_secs;
use crate::objectives::{self, DEFAULT_BUDGET_MINUTES, Objective, State};
use crate::types::Session;

/// Longueur au plus du titre d'un objectif, tiré de son but.
const TITLE_MAX: usize = 60;

#[tauri::command]
pub(crate) fn objectives_list(state: S) -> Vec<Objective> {
    state.objectives.list(&state.data_dir)
}

/// Crée un objectif : une conversation de l'Assistant, dont le premier message est le but.
#[tauri::command]
pub(crate) fn objective_create(state: S, goal: String, budget_minutes: Option<u32>) -> Result<Session, String> {
    let goal = goal.trim().to_string();
    if goal.is_empty() {
        return Err("Dis ce que Willy doit poursuivre.".into());
    }
    let project = state.store.assistant_project(&state.data_dir.join("assistant")).map_err(e)?;
    let session = state.store.create_session(&project.id).map_err(e)?;
    let first_line = goal.lines().next().unwrap_or_default();
    let title: String = first_line.chars().take(TITLE_MAX).collect();
    let title = if title.len() < first_line.len() { format!("{}…", title.trim_end()) } else { title };
    state.store.rename_session(&session.id, &title).map_err(e)?;
    let now = now_secs();
    state.objectives.with(&state.data_dir, |l| {
        l.push(Objective {
            session_id: session.id.clone(),
            goal: goal.clone(),
            state: State::Active,
            created: now,
            wake: None,
            budget_minutes: budget_minutes.unwrap_or(DEFAULT_BUDGET_MINUTES).max(1),
            used_day: String::new(),
            used_secs: 0,
            seen: now,
            log: vec![],
        })
    });
    state.signal("objectives", "");
    crate::runner::send(&state, &session.id, format!("Nouvel objectif : {goal}"), vec![]).map_err(e)?;
    state.store.session(&session.id).map_err(e)
}

/// Pause (plus de réveil), reprise, ou fini.
#[tauri::command]
pub(crate) fn objective_set_state(state: S, session_id: String, value: State) -> Result<(), String> {
    state
        .objectives
        .update(&state.data_dir, &session_id, |o| {
            o.state = value;
            if value == State::Done {
                o.wake = None;
            }
        })
        .map_err(e)?;
    state.signal("objectives", "");
    Ok(())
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
    if state.objectives.update(&state.data_dir, &session_id, |o| o.seen = now_secs()).is_ok() {
        state.signal("objectives", "");
    }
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
