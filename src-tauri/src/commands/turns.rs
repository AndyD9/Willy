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

/// Retire un message de l'utilisateur et la suite, pour le renvoyer ou le modifier : le dernier,
/// ou celui qui est `back` messages plus haut. Les fichiers déjà modifiés par l'agent ne sont
/// pas restaurés.
#[tauri::command]
pub(crate) fn rewind_session(state: S, session_id: String, expected: String, back: Option<usize>) -> Result<Option<Rewound>, String> {
    if state.is_running(&session_id) {
        return Err("Willy travaille encore dans cette session.".into());
    }
    let m = state.store.rewind_user(&session_id, back.unwrap_or(0), &expected).map_err(e)?;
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

/// Résume la session et ouvre la suite dans une session neuve, qui part de ce résumé, du plan et
/// des passages épinglés. Renvoie cette session, ou rien si le résumé a échoué (l'erreur est
/// alors dans le fil).
#[tauri::command]
pub(crate) async fn continue_session(state: S<'_>, session_id: String) -> Result<Option<crate::types::Session>, String> {
    let ctx = runner::start(&state, &session_id).map_err(e)?;
    let (ctx, changed) = agent::with_live_servers(ctx).await;
    if changed {
        ctx.state.signal("settings", "");
    }
    Ok(agent::run_continue(ctx).await)
}

/// Épingle un passage du fil : il sera recopié tel quel dans chaque résumé du contexte.
/// Renvoie la liste à jour.
#[tauri::command]
pub(crate) fn add_pin(state: S, session_id: String, text: String) -> Result<Vec<String>, String> {
    let mut pins = state.store.pins(&session_id).map_err(e)?;
    if crate::compact::push_pin(&mut pins, &text).map_err(e)? {
        state.store.set_pins(&session_id, &pins).map_err(e)?;
    }
    Ok(pins)
}

#[tauri::command]
pub(crate) fn remove_pin(state: S, session_id: String, index: usize) -> Result<Vec<String>, String> {
    let mut pins = state.store.pins(&session_id).map_err(e)?;
    if index < pins.len() {
        pins.remove(index);
        state.store.set_pins(&session_id, &pins).map_err(e)?;
    }
    Ok(pins)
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
