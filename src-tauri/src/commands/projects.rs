//! Projets : liste, ajout, retrait.

use super::{e, S};
use crate::terminal::Terminals;
use crate::types::*;
use std::path::PathBuf;
use tauri::State;

#[tauri::command]
pub(crate) fn list_projects(state: S) -> Result<Vec<Project>, String> {
    state.store.projects().map_err(e)
}

/// Projet caché des conversations de l'Assistant, créé au premier appel.
#[tauri::command]
pub(crate) fn assistant_project(state: S) -> Result<Project, String> {
    state.assistant_project().map_err(e)
}

#[tauri::command]
pub(crate) fn add_project(state: S, path: String) -> Result<Project, String> {
    if !PathBuf::from(&path).is_dir() {
        return Err(format!("{path} n'est pas un dossier"));
    }
    state.store.add_project(&path).map_err(e)
}

/// Range une session sans dossier dans Dossiers : son dossier devient un dossier comme les autres.
#[tauri::command]
pub(crate) fn keep_loose_project(state: S, id: String) -> Result<Project, String> {
    state.store.keep_loose_project(&id).map_err(e)
}

/// Retire le projet et ses sessions de Willy. Son dossier n'est pas touché, ni ceux de ses sessions
/// isolées : ils peuvent contenir du travail que rien d'autre ne garde.
#[tauri::command]
pub(crate) async fn remove_project(state: S<'_>, terms: State<'_, Terminals>, id: String) -> Result<(), String> {
    if id == crate::store::ASSISTANT_PROJECT {
        return Err("le projet de l'Assistant ne se retire pas".into());
    }
    let room = state.store.room(&id).map_err(e)?;
    let sessions: Vec<String> = state.store.sessions(&id).map_err(e)?.into_iter().chain(room).map(|s| s.id).collect();
    for session in &sessions {
        super::sessions::halt(&state, &terms, session)?;
    }
    state.store.remove_project(&id).map_err(e)?;
    for session in &sessions {
        state.forget(session);
    }
    Ok(())
}
