//! Le salon d'un projet et les sessions que les bots y proposent (voir `room.rs`).

use super::{e, S};
use crate::room;
use crate::store::{Plan, Proposal};
use crate::types::Session;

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
