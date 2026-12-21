//! Les bots d'une session : qui la mène, qui y est (voir `bots.rs`).

use super::{e, S};
use crate::types::Session;

/// Rien ne tourne dans la session : ses bots peuvent changer.
pub(super) fn at_rest(state: &S, id: &str) -> Result<(), String> {
    if state.is_running(id) {
        return Err("Attends la fin du tour pour changer qui répond ici.".into());
    }
    if state.agent_runs.has(id) {
        return Err("Un agent de cette session tourne dans son terminal : ferme-le d'abord.".into());
    }
    Ok(())
}

/// La session telle qu'elle est enregistrée, après un changement annoncé aux clients.
pub(super) fn renewed(state: &S, id: &str) -> Result<Session, String> {
    let session = state.store.session(id).map_err(e)?;
    state.signal("sessions", &session.project_id);
    Ok(session)
}

/// Ce bot mène désormais la session : il répond quand personne n'est cité. Il y entre s'il n'y était
/// pas ; un bot en ligne reçoit alors, avec le prochain message, le compte rendu de ce qui précède.
#[tauri::command]
pub(crate) fn set_session_lead(state: S, id: String, bot: String) -> Result<Session, String> {
    let settings = state.store.settings().map_err(e)?;
    crate::runner::check_bot(&settings, &bot).map_err(e)?;
    at_rest(&state, &id)?;
    // Dans une session vide, il est seul : personne d'autre n'a encore été invité.
    if state.store.has_messages(&id).map_err(e)? || state.store.session(&id).map_err(e)?.bots.len() > 1 {
        state.store.set_lead(&id, &bot)
    } else {
        state.store.choose_only(&id, &bot)
    }
    .map_err(e)?;
    renewed(&state, &id)
}

#[tauri::command]
pub(crate) fn invite_bot(state: S, id: String, bot: String) -> Result<Session, String> {
    let settings = state.store.settings().map_err(e)?;
    crate::runner::check_bot(&settings, &bot).map_err(e)?;
    state.store.invite(&id, &bot).map_err(e)?;
    renewed(&state, &id)
}

#[tauri::command]
pub(crate) fn dismiss_bot(state: S, id: String, bot: String) -> Result<Session, String> {
    at_rest(&state, &id)?;
    // Parti du salon, il n'y supervise plus rien.
    if state.store.session(&id).map_err(e)?.overseer.is_some_and(|o| o.bot == bot) {
        crate::room::overseer::appoint(&state, &id, None).map_err(e)?;
    }
    state.store.dismiss(&id, &bot).map_err(e)?;
    // Son processus s'arrête : il rechargera sa conversation s'il revient.
    state.connections.close(&id, Some(&bot));
    renewed(&state, &id)
}
