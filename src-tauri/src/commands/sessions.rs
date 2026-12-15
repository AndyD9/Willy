//! Sessions : création (isolée ou non), suppression, modifications, contenu affiché.

use super::{e, S};
use crate::terminal::Terminals;
use crate::types::*;
use crate::{agent, tools, worktree};
use serde::Serialize;
use std::path::PathBuf;
use tauri::State;

#[tauri::command]
pub(crate) fn list_sessions(state: S, project_id: String) -> Result<Vec<Session>, String> {
    state.store.sessions(&project_id).map_err(e)
}

/// `isolated` : la session travaille dans son propre worktree git, sur sa propre branche.
/// `agent` : elle est menée par cet agent CLI au lieu de la boucle de Willy.
#[tauri::command]
pub(crate) async fn create_session(
    state: S<'_>,
    project_id: String,
    isolated: bool,
    agent: Option<String>,
) -> Result<Session, String> {
    let Some(agent) = agent else {
        return crate::runner::create_session(&state, &project_id, isolated).await.map_err(e);
    };
    // L'agent est vérifié avant de créer la session (et son worktree).
    let agent = super::agents::known(&state, &agent)?;
    let session = crate::runner::create_session(&state, &project_id, isolated).await.map_err(e)?;
    super::agents::assign(&state, &session, &agent)
}

/// Lance la même demande sur plusieurs moteurs (null = le modèle local), une session isolée par
/// moteur : voir `batch.rs`.
#[tauri::command]
pub(crate) async fn launch_batch(
    state: S<'_>,
    project_id: String,
    engines: Vec<Option<String>>,
    text: String,
    attachments: Vec<String>,
) -> Result<Vec<Session>, String> {
    crate::batch::launch(&state, &project_id, engines, text, attachments).await.map_err(e)
}

/// Garde le travail d'une session isolée : fusionne sa branche dans la branche courante du projet.
#[tauri::command]
pub(crate) async fn keep_session(state: S<'_>, id: String) -> Result<crate::batch::Kept, String> {
    crate::batch::keep(&state, &id).await.map_err(e)
}

#[tauri::command]
pub(crate) async fn delete_session(
    state: S<'_>,
    terms: State<'_, Terminals>,
    id: String,
) -> Result<(), String> {
    state.cancel(&id);
    // Le CLI de la session s'arrête avec elle.
    if let Some(term) = state.agent_runs.remove(&id) {
        terms.close(&term);
    }
    state.acp.close(&id);
    let session = state.store.session(&id).map_err(e)?;
    if let Some(wt) = session.worktree {
        let project = state.store.project(&session.project_id).map_err(e)?;
        tauri::async_runtime::spawn_blocking(move || worktree::remove(&PathBuf::from(project.path), &PathBuf::from(wt)))
            .await
            .map_err(e)?
            .map_err(e)?;
    }
    state.store.delete_session(&id).map_err(e)?;
    // Un objectif disparaît avec sa conversation.
    state.objectives.with(&state.data_dir, |l| l.retain(|o| o.session_id != id));
    state.signal("objectives", "");
    state.forget(&id);
    Ok(())
}

/// Une image renvoyée par un outil de la session (voir `images`), en octets.
#[tauri::command]
pub(crate) fn read_image(state: S, session_id: String, name: String) -> Result<tauri::ipc::Response, String> {
    crate::images::read(&state.data_dir, &session_id, &name).map(tauri::ipc::Response::new).map_err(e)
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
    /// Passages épinglés par l'utilisateur.
    pins: Vec<String>,
    /// Fichiers modifiés dans la session dont celle-ci est la suite.
    carried_files: Vec<String>,
    running: bool,
    /// Fichiers d'instructions lus pour cette session : celui du projet, celui de tous les projets.
    instructions: agent::Instructions,
    usage: Option<ContextUsage>,
    /// Agent CLI qui pilote la session, s'il y en a un.
    supervision: Option<crate::supervise::Supervision>,
    /// Moteur actuel de la session : un agent CLI, ou le modèle local (None).
    agent: Option<String>,
}

#[tauri::command]
pub(crate) fn get_session_data(state: S, id: String) -> Result<SessionData, String> {
    let root = state.store.session_root(&id).map_err(e)?;
    let settings = state.store.settings().map_err(e)?;
    Ok(SessionData {
        messages: state.store.all_messages(&id).map_err(e)?,
        plan: state.store.plan(&id).map_err(e)?,
        pins: state.store.pins(&id).map_err(e)?,
        carried_files: state.store.carried_files(&id).map_err(e)?,
        running: state.is_running(&id),
        instructions: agent::instructions_state(&root),
        usage: agent::estimate_usage(&state, &id, &root, &settings).ok(),
        supervision: crate::supervise::supervision_of(&state, &id),
        agent: state.store.session(&id).map_err(e)?.agent,
    })
}

/// Ouvre dans l'éditeur par défaut le fichier d'instructions de la session, ou celui de tous les
/// projets (`global`), en le créant s'il n'existe pas. Renvoie l'état des deux fichiers.
#[tauri::command]
pub(crate) fn open_instructions(state: S, session_id: String, global: bool) -> Result<agent::Instructions, String> {
    let root = state.store.session_root(&session_id).map_err(e)?;
    let path = if global { agent::ensure_global_instructions_file() } else { agent::ensure_instructions_file(&root) }.map_err(e)?;
    tauri_plugin_opener::open_path(&path, None::<&str>).map_err(e)?;
    Ok(agent::instructions_state(&root))
}

/// État des fichiers d'instructions d'une session, relu quand l'utilisateur revient de son éditeur.
#[tauri::command]
pub(crate) fn instructions_state(state: S, session_id: String) -> Result<agent::Instructions, String> {
    Ok(agent::instructions_state(&state.store.session_root(&session_id).map_err(e)?))
}

/// Sessions dont un message contient tous les mots cherchés (⌘K).
#[tauri::command]
pub(crate) fn search_messages(state: S, query: String) -> Result<Vec<crate::store::MessageHit>, String> {
    state.store.search_messages(&query, 20).map_err(e)
}

/// Chemins du dossier de la session qui correspondent à la saisie (pièces jointes).
#[tauri::command]
pub(crate) async fn search_files(state: S<'_>, session_id: String, query: String) -> Result<Vec<String>, String> {
    let root = state.store.session_root(&session_id).map_err(e)?;
    tauri::async_runtime::spawn_blocking(move || tools::search_paths(&root, &query))
        .await
        .map_err(e)
}
