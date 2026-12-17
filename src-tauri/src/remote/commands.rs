//! Les commandes permises à un téléphone. Chacune appelle la même fonction que la fenêtre : rien
//! n'est décidé ici.

use crate::commands::sessions;
use crate::state::{AppState, Decision, Verdict};
use crate::types::Draft;
use crate::{objectives, runner};
use anyhow::{Result, bail};
use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;
use willy_remote::protocol::{Command, ObjectiveState};

fn json(value: impl Serialize) -> Result<Value> {
    Ok(serde_json::to_value(value)?)
}

/// Messages dont on se souvient : bien plus qu'un téléphone n'en garde en attente.
const REMEMBERED: usize = 500;

/// Ce message n'est-il pas déjà arrivé ?
fn first_time(state: &AppState, id: &str) -> bool {
    let mut received = state.remote.received.lock().unwrap();
    if received.iter().any(|known| known == id) {
        return false;
    }
    received.push_back(id.into());
    if received.len() > REMEMBERED {
        received.pop_front();
    }
    true
}

pub(super) async fn run(state: &Arc<AppState>, command: Command) -> Result<Value> {
    match command {
        Command::ListProjects => json(state.store.projects()?),
        Command::AssistantProject => json(state.assistant_project()?),
        Command::ListSessions { project_id } => json(state.store.sessions(&project_id)?),
        Command::SessionChanges { id } => json(sessions::changes(state, &id).await?),
        Command::SessionDiff { id } => json(sessions::diff(state, &id).await?),
        Command::ObjectivesList => json(state.objectives.list(&state.data_dir)),
        Command::MachineStatus => json(state.machine.status(&state.data_dir)),
        Command::MacStatus => json(super::recent::mac_status(state).await?),
        Command::Recent { since } => json(super::recent::list(state, since)?),
        Command::CreateSession { project_id, isolated } => json(runner::create_session(state, &project_id, isolated).await?),
        Command::SendMessage { session_id, text, sent_id } => {
            if text.trim().is_empty() {
                bail!("Le message est vide.");
            }
            if !first_time(state, &sent_id) {
                return json(true);
            }
            let sent = runner::send(state, &session_id, Draft { text, attachments: vec![], sent_id: Some(sent_id.clone()) });
            if sent.is_err() {
                state.remote.received.lock().unwrap().retain(|known| *known != sent_id);
            }
            json(sent?)
        }
        Command::CancelTurn { session_id } => {
            runner::cancel(state, &session_id);
            json(())
        }
        Command::RespondPermission { request_id, allow } => {
            let verdict = if allow { Verdict::Allow } else { Verdict::Deny };
            json(state.answer(&request_id, Decision::from_user(verdict)))
        }
        Command::ObjectiveCreate { goal, budget_minutes } => json(objectives::create(state, &goal, budget_minutes)?),
        Command::ObjectiveSetState { session_id, value } => {
            let value = match value {
                ObjectiveState::Active => objectives::State::Active,
                ObjectiveState::Paused => objectives::State::Paused,
                ObjectiveState::Done => objectives::State::Done,
            };
            json(objectives::set_state(state, &session_id, value)?)
        }
        Command::ObjectiveWakeNow { session_id } => json(objectives::wake_now(state, &session_id)?),
        Command::ObjectiveSeen { session_id } => {
            objectives::seen(state, &session_id);
            json(())
        }
        Command::StopAll => json(runner::stop_all(state).await?),
    }
}
