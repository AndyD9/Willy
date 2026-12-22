//! Le salon d'un projet et les sessions que les bots y proposent (voir `room.rs`).

use super::{S, e};
use crate::room;
use crate::store::{Plan, Proposal};
use crate::types::{Overseer, Session};

#[tauri::command]
pub(crate) fn open_room(state: S, project_id: String) -> Result<Session, String> {
    room::open(&state, &project_id).map_err(e)
}

/// Lance la session proposée ; `plan` : telle que l'utilisateur l'a retouchée.
#[tauri::command]
pub(crate) async fn launch_proposal(state: S<'_>, id: String, plan: Option<Plan>) -> Result<Session, String> {
    room::launch(&state, &id, plan).await.map_err(e)
}

#[tauri::command]
pub(crate) fn ignore_proposal(state: S, id: String) -> Result<Proposal, String> {
    room::ignore(&state, &id).map_err(e)
}

/// Nomme le bot qui lance des sessions sans attendre l'utilisateur ; None : plus aucun. Accepté en plein
/// tour : c'est aussi la façon de l'arrêter.
#[tauri::command]
pub(crate) fn set_overseer(state: S, room_id: String, overseer: Option<Overseer>) -> Result<Session, String> {
    room::overseer::appoint(&state, &room_id, overseer).map_err(e)?;
    state.store.session(&room_id).map_err(e)
}
