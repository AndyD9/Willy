//! Index des documents d'un projet : sources, indexation en arrière-plan, recherche.

use super::{e, S};
use crate::index;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter};

#[tauri::command]
pub(crate) fn index_status(state: S, project_id: String) -> Result<index::Status, String> {
    index::status(&state.store, &project_id).map_err(e)
}

#[tauri::command]
pub(crate) fn index_running(state: S, project_id: String) -> bool {
    state.indexing.lock().unwrap().contains(&project_id)
}

#[tauri::command]
pub(crate) fn add_doc_source(state: S, project_id: String, path: String) -> Result<(), String> {
    index::add_source(&state.store, &project_id, &path).map_err(e)
}

#[tauri::command]
pub(crate) fn remove_doc_source(state: S, project_id: String, path: String) -> Result<(), String> {
    index::remove_source(&state.store, &project_id, &path).map_err(e)
}

/// Lance l'indexation en arrière-plan ; la progression arrive par l'événement "index".
#[tauri::command]
pub(crate) fn index_project(app: AppHandle, state: S, project_id: String) -> Result<(), String> {
    let project = state.store.project(&project_id).map_err(e)?;
    if !state.indexing.lock().unwrap().insert(project_id.clone()) {
        return Err("Indexation déjà en cours.".into());
    }
    let st = state.inner().clone();
    tauri::async_runtime::spawn(async move {
        let settings = st.store.settings().unwrap_or_default();
        let a = app.clone();
        let progress = move |p: index::Progress| {
            let _ = a.emit("index", p);
        };
        let r = index::sync(&st.store, &st.http, &settings, &project_id, &PathBuf::from(&project.path), &progress).await;
        st.indexing.lock().unwrap().remove(&project_id);
        if let Err(err) = r {
            let _ = app.emit(
                "index",
                index::Progress { project_id, phase: format!("error:{err:#}"), done: 0, total: 0, current: None },
            );
        }
    });
    Ok(())
}

#[tauri::command]
pub(crate) async fn search_docs(state: S<'_>, project_id: String, query: String) -> Result<Vec<index::Hit>, String> {
    let settings = state.store.settings().map_err(e)?;
    index::search(&state.store, &state.http, &settings, &project_id, &query, 10).await.map_err(e)
}
