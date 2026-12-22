//! Tours de l'agent : message, plan, résumé du contexte, retour arrière, arrêt, permissions.

use super::{S, apart, e};
use crate::state::AppState;
use crate::types::Draft;
use crate::{agent, runner};
use serde::Serialize;

#[tauri::command]
pub(crate) fn send_message(state: S, session_id: String, message: Draft) -> Result<bool, String> {
    runner::send(&state, &session_id, message).map_err(e)
}

/// Retire le message qui attend la fin du tour.
#[tauri::command]
pub(crate) fn cancel_queued(state: S, session_id: String) {
    runner::cancel_queued(&state, &session_id);
}

#[derive(Serialize)]
pub(crate) struct Rewound {
    text: String,
    attachments: Vec<String>,
    /// Fichiers remis dans leur état d'avant, et ceux qui n'ont pas pu l'être.
    restored: Vec<String>,
    not_restored: Vec<String>,
}

/// Chemins relatifs au dossier de la session, pour l'affichage.
fn shown(state: &AppState, session_id: &str, paths: Vec<std::path::PathBuf>) -> Vec<String> {
    let root = state.store.session_root(session_id).unwrap_or_default();
    paths.iter().map(|p| p.strip_prefix(&root).unwrap_or(p).to_string_lossy().replace('\\', "/")).collect()
}

/// Retire un message de l'utilisateur et la suite, pour le renvoyer ou le modifier : le dernier,
/// ou celui qui est `back` messages plus haut. `restore` : les fichiers que l'agent a écrits
/// depuis reviennent à leur état d'avant (voir `checkpoint.rs`) ; sinon ils restent tels quels.
#[tauri::command]
pub(crate) async fn rewind_session(
    state: S<'_>,
    session_id: String,
    expected: String,
    back: Option<usize>,
    restore: Option<bool>,
) -> Result<Option<Rewound>, String> {
    apart(&state, move |state| {
        if state.is_running(&session_id) {
            return Err("Willy travaille encore dans cette session.".into());
        }
        let Some(m) = state.store.rewind_user(&session_id, back.unwrap_or(0), &expected).map_err(e)? else { return Ok(None) };
        state.rewound(&session_id);
        let turn = m.db_id.unwrap_or(i64::MAX);
        let restored = if restore == Some(true) {
            crate::checkpoint::restore_since(&state.data_dir, &session_id, turn)
        } else {
            crate::checkpoint::discard_since(&state.data_dir, &session_id, turn);
            Default::default()
        };
        Ok(Some(Rewound {
            text: m.content,
            attachments: m.attachments,
            restored: shown(state, &session_id, restored.files),
            not_restored: shown(state, &session_id, restored.failed),
        }))
    })
    .await
}

/// Ce que restaurer les fichiers changerait (voir `restorable_files`), en diff unifié de l'état
/// actuel vers l'état restauré.
#[tauri::command]
pub(crate) async fn restore_preview(state: S<'_>, session_id: String, expected: String, back: usize) -> Result<String, String> {
    apart(&state, move |state| {
        let Some(m) = state.store.user_message(&session_id, back, &expected).map_err(e)? else { return Ok(String::new()) };
        let root = state.store.session_root(&session_id).map_err(e)?;
        Ok(crate::checkpoint::preview_since(&state.data_dir, &session_id, m.db_id.unwrap_or(i64::MAX), &root))
    })
    .await
}

/// Ouvre une session neuve qui reprend la conversation jusqu'au message visé, lui non compris :
/// l'original reste entier. Les fichiers ne bougent pas. Renvoie la session et le message, à
/// remettre dans la zone de saisie.
#[tauri::command]
pub(crate) async fn fork_session(state: S<'_>, session_id: String, expected: String, back: usize) -> Result<Forked, String> {
    apart(&state, move |state| {
        crate::room::refuse(state, &session_id).map_err(e)?;
        let store = &state.store;
        let old = store.session(&session_id).map_err(e)?;
        if old.worktree.is_some() {
            return Err("Une session isolée garde sa branche : elle ne se reprend pas ailleurs.".into());
        }
        let Some(m) = store.user_message(&session_id, back, &expected).map_err(e)? else {
            return Err("Ce message n'est plus à cette place dans la conversation enregistrée.".into());
        };
        let next = store.create_session(&old.project_id).map_err(e)?;
        let seed = || -> anyhow::Result<()> {
            store.copy_messages_before(&session_id, &next.id, m.db_id.unwrap_or(0))?;
            store.copy_bots(&session_id, &next.id)?;
            store.set_pins(&next.id, &store.pins(&session_id)?)?;
            store.set_carried_files(&next.id, &store.carried_files(&session_id)?)?;
            store.set_continued_from(&next.id, &session_id)?;
            let title: String = format!("Variante · {}", old.title).chars().take(60).collect();
            store.rename_session(&next.id, &title)
        };
        // Pas de session à moitié préparée dans la liste.
        if let Err(err) = seed() {
            let _ = store.delete_session(&next.id);
            return Err(e(err));
        }
        crate::images::copy_all(&state.data_dir, &session_id, &next.id);
        Ok(Forked { session: store.session(&next.id).map_err(e)?, text: m.content, attachments: m.attachments })
    })
    .await
}

#[derive(Serialize)]
pub(crate) struct Forked {
    session: crate::types::Session,
    text: String,
    attachments: Vec<String>,
}

/// Le texte du dernier résumé de la session, sans l'en-tête ni les faits ajoutés par Willy.
#[tauri::command]
pub(crate) fn summary_text(state: S, session_id: String) -> Result<Option<String>, String> {
    Ok(state.store.last_summary(&session_id).map_err(e)?.map(|c| crate::compact::strip_summary_header(&c)))
}

/// Remplace le texte du dernier résumé par celui que l'utilisateur a corrigé : c'est ce que le
/// modèle lira à la place des messages résumés.
#[tauri::command]
pub(crate) fn edit_summary(state: S, session_id: String, text: String) -> Result<(), String> {
    if state.is_running(&session_id) {
        return Err("Willy travaille encore dans cette session.".into());
    }
    if text.trim().is_empty() {
        return Err("Un résumé vide ferait tout oublier au modèle.".into());
    }
    state.store.update_last_summary(&session_id, |content| crate::compact::replace_summary(content, &text)).map_err(e)?;
    state.signal("session-reload", &session_id);
    Ok(())
}

/// Fichiers que Willy peut remettre dans leur état d'avant si la conversation reprend au message
/// visé (voir `rewind_session`). Vide si ce message n'est plus à cette place.
#[tauri::command]
pub(crate) async fn restorable_files(state: S<'_>, session_id: String, expected: String, back: usize) -> Result<Vec<String>, String> {
    apart(&state, move |state| {
        let Some(m) = state.store.user_message(&session_id, back, &expected).map_err(e)? else { return Ok(Vec::new()) };
        let files = crate::checkpoint::files_since(&state.data_dir, &session_id, m.db_id.unwrap_or(i64::MAX));
        Ok(shown(state, &session_id, files))
    })
    .await
}

#[tauri::command]
pub(crate) fn compact_session(state: S, session_id: String) -> Result<(), String> {
    let ctx = runner::start(&state, &session_id).map_err(e)?;
    runner::spawn(ctx, agent::run_compact);
    Ok(())
}

#[tauri::command]
pub(crate) fn plan_task(state: S, session_id: String, message: Draft) -> Result<(), String> {
    crate::room::refuse(&state, &session_id).map_err(e)?;
    let ctx = runner::start(&state, &session_id).map_err(e)?;
    runner::spawn(ctx, |ctx| agent::run_plan(ctx, message));
    Ok(())
}

/// Résume la session et ouvre la suite dans une session neuve, qui part de ce résumé, du plan et
/// des passages épinglés. Renvoie cette session, ou rien si le résumé a échoué (l'erreur est
/// alors dans le fil).
#[tauri::command]
pub(crate) async fn continue_session(state: S<'_>, session_id: String) -> Result<Option<crate::types::Session>, String> {
    crate::room::refuse(&state, &session_id).map_err(e)?;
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
        save_pins(&state, &session_id, &pins)?;
    }
    Ok(pins)
}

#[tauri::command]
pub(crate) fn remove_pin(state: S, session_id: String, index: usize) -> Result<Vec<String>, String> {
    let mut pins = state.store.pins(&session_id).map_err(e)?;
    if index < pins.len() {
        pins.remove(index);
        save_pins(&state, &session_id, &pins)?;
    }
    Ok(pins)
}

/// Enregistre les épingles et les reporte dans le dernier résumé : le modèle les voit (ou ne les
/// voit plus) dès le prochain tour, sans attendre le résumé suivant.
fn save_pins(state: &S, session_id: &str, pins: &[String]) -> Result<(), String> {
    state.store.set_pins(session_id, pins).map_err(e)?;
    state.store.update_last_summary(session_id, |content| crate::compact::replace_pins(content, pins)).map_err(e)
}

/// Passer une étape du plan en cours (prise en compte avant son lancement).
#[tauri::command]
pub(crate) fn skip_step(state: S, session_id: String, index: usize) {
    state.session(&session_id, |s| s.skipped.insert(index));
}

#[tauri::command]
pub(crate) fn cancel_turn(state: S, session_id: String) {
    runner::cancel(&state, &session_id);
}

#[tauri::command]
pub(crate) fn respond_permission(state: S, request_id: String, decision: crate::state::Verdict) {
    state.answer(&request_id, crate::state::Decision::from_user(decision));
}
