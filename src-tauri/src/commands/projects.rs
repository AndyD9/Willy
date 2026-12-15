//! Projets : liste, ajout, retrait.

use super::{e, S};
use crate::types::*;
use std::path::PathBuf;

#[tauri::command]
pub(crate) fn list_projects(state: S) -> Result<Vec<Project>, String> {
    state.store.projects().map_err(e)
}

/// Projet caché des conversations de l'Assistant, créé au premier appel.
#[tauri::command]
pub(crate) fn assistant_project(state: S) -> Result<Project, String> {
    state.store.assistant_project(&state.data_dir.join("assistant")).map_err(e)
}

#[tauri::command]
pub(crate) fn add_project(state: S, path: String) -> Result<Project, String> {
    if !PathBuf::from(&path).is_dir() {
        return Err(format!("{path} n'est pas un dossier"));
    }
    state.store.add_project(&path).map_err(e)
}

#[tauri::command]
pub(crate) fn remove_project(state: S, id: String) -> Result<(), String> {
    if id == crate::store::ASSISTANT_PROJECT {
        return Err("le projet de l'Assistant ne se retire pas".into());
    }
    state.store.remove_project(&id).map_err(e)
}
