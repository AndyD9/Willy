//! Tours de l'agent : message, plan, résumé du contexte, retour arrière, arrêt, permissions.

use super::{e, S};
use crate::agent;
use crate::types::*;
use serde::Serialize;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use tokio_util::sync::CancellationToken;

/// Prépare le contexte d'un tour d'agent et marque la session comme occupée.
fn start_run(app: AppHandle, state: &S, session_id: String) -> Result<agent::Ctx, String> {
    let root = state.store.session_root(&session_id).map_err(e)?;
    let settings = state.store.settings().map_err(e)?;
    if settings.endpoint("main").model.trim().is_empty() {
        return Err("Aucun modèle choisi : ouvre les réglages.".into());
    }
    let cancel = CancellationToken::new();
    // Un seul tour à la fois : le jeton du tour en cours n'est jamais remplacé.
    let busy = state.session(&session_id, |s| {
        if s.running.is_some() {
            return true;
        }
        s.running = Some(cancel.clone());
        false
    });
    if busy {
        return Err("Willy travaille déjà dans cette session.".into());
    }
    Ok(agent::Ctx {
        emitter: Arc::new(move |env: EventEnvelope| {
            let _ = app.emit("agent", env);
        }),
        state: state.inner().clone(),
        session_id,
        root,
        settings,
        cancel,
    })
}

#[tauri::command]
pub(crate) fn send_message(
    app: AppHandle,
    state: S,
    session_id: String,
    text: String,
    attachments: Vec<String>,
) -> Result<(), String> {
    let ctx = start_run(app, &state, session_id)?;
    tauri::async_runtime::spawn(agent::run_turn(ctx, text, attachments));
    Ok(())
}

#[derive(Serialize)]
pub(crate) struct Rewound {
    text: String,
    attachments: Vec<String>,
}

/// Retire le dernier message de l'utilisateur et la suite, pour le renvoyer ou le modifier.
/// Les fichiers déjà modifiés par l'agent ne sont pas restaurés.
#[tauri::command]
pub(crate) fn rewind_session(state: S, session_id: String, expected: String) -> Result<Option<Rewound>, String> {
    if state.is_running(&session_id) {
        return Err("Willy travaille encore dans cette session.".into());
    }
    let m = state.store.rewind_last_user(&session_id, &expected).map_err(e)?;
    Ok(m.map(|m| Rewound { text: m.content, attachments: m.attachments }))
}

#[tauri::command]
pub(crate) fn compact_session(app: AppHandle, state: S, session_id: String) -> Result<(), String> {
    let ctx = start_run(app, &state, session_id)?;
    tauri::async_runtime::spawn(agent::run_compact(ctx));
    Ok(())
}

#[tauri::command]
pub(crate) fn plan_task(app: AppHandle, state: S, session_id: String, text: String) -> Result<(), String> {
    let ctx = start_run(app, &state, session_id)?;
    tauri::async_runtime::spawn(agent::run_plan(ctx, text));
    Ok(())
}

/// Passer une étape du plan en cours (prise en compte avant son lancement).
#[tauri::command]
pub(crate) fn skip_step(state: S, session_id: String, index: usize) {
    state.session(&session_id, |s| s.skipped.insert(index));
}

#[tauri::command]
pub(crate) fn cancel_turn(state: S, session_id: String) {
    state.cancel(&session_id);
}

#[tauri::command]
pub(crate) fn respond_permission(state: S, request_id: String, decision: String) {
    if let Some(tx) = state.pending.lock().unwrap().remove(&request_id) {
        let _ = tx.send(decision);
    }
}
