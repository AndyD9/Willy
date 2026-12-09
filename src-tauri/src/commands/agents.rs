//! Agents CLI qui mènent une session dans un terminal (voir `agents.rs`) : liste, choix du
//! moteur d'une session, lancement et reprise du CLI.

use super::{e, S};
use crate::agents::{self, Status};
use crate::terminal::{self, Spawn, Terminals};
use crate::types::{ExternalAgent, Session};
use base64::Engine;
use serde::Serialize;
use crate::state::AppState;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};

/// Un agent des réglages, et s'il est installé sur cette machine.
#[derive(Serialize)]
pub(crate) struct AgentInfo {
    id: String,
    name: String,
    found: bool,
    /// Willy sait converser avec lui dans le fil, sans terminal.
    chat: bool,
}

#[tauri::command]
pub(crate) async fn list_agents(state: S<'_>) -> Result<Vec<AgentInfo>, String> {
    let agents = state.store.settings().map_err(e)?.agents;
    // La première recherche interroge le shell de connexion : hors du fil de l'interface.
    tauri::async_runtime::spawn_blocking(move || {
        agents
            .into_iter()
            .map(|a| AgentInfo { found: agents::find(&a.command).is_some(), chat: !a.chat.is_empty(), id: a.id, name: a.name })
            .collect()
    })
    .await
    .map_err(e)
}

/// L'agent `id` des réglages.
pub(super) fn known(state: &S, id: &str) -> Result<ExternalAgent, String> {
    state.store.settings().map_err(e)?.agent(id).cloned().ok_or_else(|| format!("agent inconnu : {id}"))
}

/// Confie la session à l'agent et la renvoie telle qu'elle est enregistrée.
pub(super) fn assign(state: &S, session: &Session, agent: &ExternalAgent) -> Result<Session, String> {
    // En chat, la session prend pour titre son premier message, comme avec le modèle local.
    let title = agent.chat.is_empty().then(|| agents::session_title(agent, session.branch.as_deref()));
    state.store.set_agent(&session.id, Some(&agent.id), title.as_deref()).map_err(e)?;
    state.store.session(&session.id).map_err(e)
}

/// Confie une session encore vide à un agent CLI.
#[tauri::command]
pub(crate) fn set_session_agent(state: S, id: String, agent: Option<String>) -> Result<Session, String> {
    let session = state.store.session(&id).map_err(e)?;
    let target = agent.as_deref().map(|a| known(&state, a)).transpose()?;
    if state.is_running(&id) {
        return Err("Attends la fin du tour pour changer de moteur.".into());
    }
    if state.agent_runs.has(&id) {
        return Err("L'agent de cette session tourne dans son terminal : ferme-le avant de changer de moteur.".into());
    }
    // L'agent resté ouvert pour l'ancien moteur (`agents/acp.rs`) s'arrête : il rechargera sa
    // conversation si on revient à lui.
    if session.agent != agent {
        state.acp.close(&id);
    }
    let Some(target) = target else {
        // Vers le modèle local : il reprend la conversation telle que Willy l'a enregistrée.
        state.store.set_agent(&id, None, None).map_err(e)?;
        return state.store.session(&id).map_err(e);
    };
    let started = state.store.has_messages(&id).map_err(e)?;
    let last = state.store.last_message_agent(&id).map_err(e)?;
    if let Some(why) = cannot_take_over(&target, started, last.as_deref()) {
        return Err(why);
    }
    assign(&state, &session, &target)
}

/// Pourquoi cet agent CLI ne peut pas prendre la conversation maintenant, s'il ne le peut pas.
/// Il le peut quand elle est vide, ou quand il en a échangé le dernier message : rien ne s'est
/// passé depuis qu'il ne sache. Sinon il faut lui raconter la suite (`agents/relay.rs`), ce que
/// Willy ne sait faire que pour un agent avec lequel il converse dans le fil.
fn cannot_take_over(agent: &ExternalAgent, started: bool, last: Option<&str>) -> Option<String> {
    if !started || last == Some(agent.id.as_str()) || !agent.chat.is_empty() {
        return None;
    }
    Some(format!(
        "{} n'a que son terminal : Willy ne peut pas lui raconter une conversation commencée sans lui.",
        agent.name
    ))
}

#[derive(Clone, Serialize)]
struct StatusEvent<'a> {
    session_id: &'a str,
    status: Status,
}

fn emit_status(app: &AppHandle, session_id: &str, status: Status) {
    let _ = app.emit("agent-status", StatusEvent { session_id, status });
}

/// Toutes les secondes : un CLI qui n'écrit plus passe en attente.
pub(crate) fn watch_status(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
        for (session_id, status) in app.state::<Arc<AppState>>().agent_runs.tick() {
            emit_status(&app, &session_id, status);
        }
    });
}

/// Le CLI en route dans une session : son terminal, et sa sortie récente à rejouer.
#[derive(Serialize)]
pub(crate) struct Attached {
    id: String,
    /// Octets bruts en base64, comme l'événement `term`.
    replay: String,
    status: Status,
}

#[tauri::command]
pub(crate) fn agent_attach(state: S, session_id: String) -> Option<Attached> {
    state.agent_runs.attach(&session_id).map(|a| Attached {
        id: a.term_id,
        replay: base64::engine::general_purpose::STANDARD.encode(a.replay),
        status: a.status,
    })
}

/// Arrête le CLI qui tourne dans le terminal de la session : la conversation continue dans le fil.
#[tauri::command]
pub(crate) fn agent_close(app: AppHandle, state: S, session_id: String) {
    if let Some(term) = state.agent_runs.remove(&session_id) {
        app.state::<Terminals>().close(&term);
        emit_status(&app, &session_id, Status::Exited);
    }
}

/// Lance le CLI de la session dans son dossier et renvoie l'id de son terminal. `resume` :
/// reprendre sa conversation au lieu d'en commencer une. Un CLI déjà en route est remplacé.
#[tauri::command]
pub(crate) async fn agent_open(
    app: AppHandle,
    state: S<'_>,
    session_id: String,
    cols: u16,
    rows: u16,
    resume: bool,
) -> Result<String, String> {
    let session = state.store.session(&session_id).map_err(e)?;
    let agent_id = session.agent.ok_or("Cette session n'est pas menée par un agent CLI.")?;
    let agent = known(&state, &agent_id)?;
    let name = agent.name.clone();
    let root = state.store.session_root(&session_id).map_err(e)?;
    let sid = session_id.clone();
    // Trouver le programme peut interroger le shell de connexion : hors du fil de l'interface.
    let program = tauri::async_runtime::spawn_blocking(move || agents::program(&agent, &sid, resume))
        .await
        .map_err(e)?
        .map_err(e)?;

    if state.is_running(&session_id) {
        return Err(format!("{name} répond dans le fil de cette session : attends la fin du tour, ou arrête-le."));
    }
    let (terms, runs) = (app.state::<Terminals>(), &state.agent_runs);
    let id = terminal::new_id();
    if let Some(old) = runs.start(&session_id, &id) {
        terms.close(&old);
    }
    let (a, b) = (app.clone(), app.clone());
    let (out_session, out_id) = (session_id.clone(), id.clone());
    let (exit_session, exit_id) = (session_id.clone(), id.clone());
    let opened = terms.open(
        &id,
        Spawn { cwd: &root, cols, rows, program: Some(&program) },
        move |bytes| {
            if let Some(status) = a.state::<Arc<AppState>>().agent_runs.output(&out_session, &out_id, bytes) {
                emit_status(&a, &out_session, status);
            }
            super::terminal::emit_output(&a, &out_id, bytes);
        },
        move || {
            if b.state::<Arc<AppState>>().agent_runs.exited(&exit_session, &exit_id) {
                emit_status(&b, &exit_session, Status::Exited);
            }
            let _ = b.emit("term-exit", exit_id);
        },
    );
    if let Err(err) = opened {
        runs.remove(&session_id);
        return Err(e(err));
    }
    state.store.set_agent_started(&session_id).map_err(e)?;
    emit_status(&app, &session_id, Status::Working);
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un agent avec lequel Willy converse dans le fil prend n'importe quelle conversation (il en
    /// reçoit le compte rendu). Un agent qui n'a que son terminal ne prend que ce qu'il connaît :
    /// une conversation vide, ou dont il a échangé le dernier message.
    #[test]
    fn a_terminal_only_agent_takes_over_only_what_it_knows() {
        let claude = ExternalAgent { id: "claude".into(), name: "Claude Code".into(), chat: "claude".into(), ..Default::default() };
        assert_eq!(cannot_take_over(&claude, false, None), None);
        assert_eq!(cannot_take_over(&claude, true, Some("claude")), None);
        assert_eq!(cannot_take_over(&claude, true, None), None);
        let codex = ExternalAgent { id: "codex".into(), name: "Codex".into(), ..Default::default() };
        assert_eq!(cannot_take_over(&codex, false, None), None);
        assert_eq!(cannot_take_over(&codex, true, Some("codex")), None);
        let after_local = cannot_take_over(&codex, true, None).unwrap();
        assert!(after_local.contains("Codex n'a que son terminal"), "{after_local}");
        assert!(cannot_take_over(&codex, true, Some("claude")).is_some());
    }
}
