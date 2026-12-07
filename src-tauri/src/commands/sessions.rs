//! Sessions : création (isolée ou non), suppression, modifications, contenu affiché.

use super::{e, S};
use crate::types::*;
use crate::{agent, tools, worktree};
use serde::Serialize;
use std::path::PathBuf;

#[tauri::command]
pub(crate) fn list_sessions(state: S, project_id: String) -> Result<Vec<Session>, String> {
    state.store.sessions(&project_id).map_err(e)
}

/// `isolated` : la session travaille dans son propre worktree git, sur sa propre branche.
#[tauri::command]
pub(crate) async fn create_session(state: S<'_>, project_id: String, isolated: bool) -> Result<Session, String> {
    let session = state.store.create_session(&project_id).map_err(e)?;
    if isolated {
        let project = state.store.project(&project_id).map_err(e)?;
        let (data_dir, sid) = (state.data_dir.clone(), session.id.clone());
        let created = tauri::async_runtime::spawn_blocking(move || {
            worktree::create(&PathBuf::from(&project.path), &data_dir, &project.name, &sid)
        })
        .await
        .map_err(e)?;
        match created {
            Ok(wt) => state
                .store
                .set_worktree(&session.id, &wt.path.to_string_lossy(), &wt.branch, &wt.base)
                .map_err(e)?,
            Err(err) => {
                let _ = state.store.delete_session(&session.id);
                return Err(format!("{err:#}"));
            }
        }
    }
    state.store.session(&session.id).map_err(e)
}

#[tauri::command]
pub(crate) async fn delete_session(state: S<'_>, id: String) -> Result<(), String> {
    state.cancel(&id);
    let session = state.store.session(&id).map_err(e)?;
    if let Some(wt) = session.worktree {
        let project = state.store.project(&session.project_id).map_err(e)?;
        tauri::async_runtime::spawn_blocking(move || worktree::remove(&PathBuf::from(project.path), &PathBuf::from(wt)))
            .await
            .map_err(e)?
            .map_err(e)?;
    }
    state.store.delete_session(&id).map_err(e)?;
    state.forget(&id);
    Ok(())
}

/// Modifications de la session : par rapport à son point de départ si elle est isolée,
/// sinon par rapport au dernier commit. None si le dossier n'est pas un dépôt git.
#[tauri::command]
pub(crate) async fn session_changes(state: S<'_>, id: String) -> Result<Option<worktree::Changes>, String> {
    let session = state.store.session(&id).map_err(e)?;
    let root = state.store.session_root(&id).map_err(e)?;
    let base = session.base.unwrap_or_else(|| "HEAD".into());
    tauri::async_runtime::spawn_blocking(move || {
        if !worktree::is_repo(&root) {
            return Ok(None);
        }
        worktree::changes(&root, &base).map(Some)
    })
    .await
    .map_err(e)?
    .map_err(e)
}

#[tauri::command]
pub(crate) async fn session_diff(state: S<'_>, id: String) -> Result<String, String> {
    let session = state.store.session(&id).map_err(e)?;
    let root = state.store.session_root(&id).map_err(e)?;
    let base = session.base.unwrap_or_else(|| "HEAD".into());
    tauri::async_runtime::spawn_blocking(move || worktree::diff(&root, &base)).await.map_err(e)?.map_err(e)
}

/// Change le mode d'autorisation d'une session ; il devient aussi celui des prochaines sessions.
#[tauri::command]
pub(crate) fn set_session_mode(state: S, id: String, mode: String) -> Result<(), String> {
    if !["manual", "auto", "full", "yolo"].contains(&mode.as_str()) {
        return Err(format!("mode inconnu : {mode}"));
    }
    state.store.set_session_mode(&id, &mode).map_err(e)
}

#[tauri::command]
pub(crate) fn rename_session(state: S, id: String, title: String) -> Result<(), String> {
    state.store.rename_session(&id, &title).map_err(e)
}

#[derive(Serialize)]
pub(crate) struct SessionData {
    messages: Vec<StoredMessage>,
    plan: Vec<TodoItem>,
    running: bool,
    /// Fichier d'instructions du projet (WILLY.md, AGENTS.md ou CLAUDE.md).
    instructions: Option<String>,
    usage: Option<ContextUsage>,
}

#[tauri::command]
pub(crate) fn get_session_data(state: S, id: String) -> Result<SessionData, String> {
    let root = state.store.session_root(&id).map_err(e)?;
    let settings = state.store.settings().map_err(e)?;
    Ok(SessionData {
        messages: state.store.all_messages(&id).map_err(e)?,
        plan: state.store.plan(&id).map_err(e)?,
        running: state.is_running(&id),
        instructions: agent::instructions_file(&root).map(String::from),
        usage: agent::estimate_usage(&state, &id, &root, &settings).ok(),
    })
}

/// Chemins du dossier de la session qui correspondent à la saisie (pièces jointes).
#[tauri::command]
pub(crate) async fn search_files(state: S<'_>, session_id: String, query: String) -> Result<Vec<String>, String> {
    let root = state.store.session_root(&session_id).map_err(e)?;
    tauri::async_runtime::spawn_blocking(move || tools::search_paths(&root, &query))
        .await
        .map_err(e)
}
