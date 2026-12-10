//! Tours de l'agent : message, plan, résumé du contexte, retour arrière, arrêt, permissions.

use super::{e, S};
use crate::{agent, runner};
use serde::Serialize;

#[tauri::command]
pub(crate) fn send_message(state: S, session_id: String, text: String, attachments: Vec<String>) -> Result<(), String> {
    runner::send(&state, &session_id, text, attachments).map_err(e)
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
    // L'agent CLI garde sa propre conversation : Willy ne peut pas lui en retirer la fin, même
    // une fois le modèle local revenu.
    if state.store.last_message_agent(&session_id).map_err(e)?.is_some() {
        return Err("Le dernier échange a eu lieu avec un agent CLI : il ne se rembobine pas.".into());
    }
    let m = state.store.rewind_last_user(&session_id, &expected).map_err(e)?;
    state.prune_images(&session_id);
    Ok(m.map(|m| Rewound { text: m.content, attachments: m.attachments }))
}

#[tauri::command]
pub(crate) fn compact_session(state: S, session_id: String) -> Result<(), String> {
    let ctx = runner::start(&state, &session_id).map_err(e)?;
    runner::spawn(ctx, agent::run_compact);
    Ok(())
}

#[tauri::command]
pub(crate) fn plan_task(state: S, session_id: String, text: String) -> Result<(), String> {
    let ctx = runner::start(&state, &session_id).map_err(e)?;
    runner::spawn(ctx, |ctx| agent::run_plan(ctx, text));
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
    // Les recadrages en attente visaient le tour arrêté.
    state.session(&session_id, |s| s.steer.clear());
}

#[tauri::command]
pub(crate) fn respond_permission(state: S, request_id: String, decision: String) {
    if let Some(tx) = state.pending.lock().unwrap().remove(&request_id) {
        let _ = tx.send(crate::state::Decision::from_user(decision));
    }
}
