//! Agents CLI (voir `agents.rs`) : liste, session confiée à un agent en terminal, lancement et
//! reprise du CLI dans un terminal.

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
    /// On peut lui choisir son modèle (`agents::picks_model`).
    models: bool,
}

#[tauri::command]
pub(crate) async fn list_agents(state: S<'_>) -> Result<Vec<AgentInfo>, String> {
    let agents = state.store.settings().map_err(e)?.agents;
    // La première recherche interroge le shell de connexion : hors du fil de l'interface.
    tauri::async_runtime::spawn_blocking(move || {
        agents
            .into_iter()
            .map(|a| AgentInfo {
                found: agents::find(&a.command).is_some(),
                chat: !a.chat.is_empty(),
                models: agents::picks_model(&a),
                id: a.id,
                name: a.name,
            })
            .collect()
    })
    .await
    .map_err(e)
}

/// L'agent `id` des réglages.
fn known(state: &S, id: &str) -> Result<ExternalAgent, String> {
    state.store.settings().map_err(e)?.agent(id).cloned().ok_or_else(|| format!("agent inconnu : {id}"))
}

/// Confie la session, encore vide, à un agent CLI qui n'a que son terminal : Willy ne saurait pas lui
/// raconter une conversation commencée sans lui.
#[tauri::command]
pub(crate) fn set_session_agent(state: S, id: String, agent: String) -> Result<Session, String> {
    crate::room::refuse(&state, &id).map_err(e)?;
    let agent = known(&state, &agent)?;
    super::bots::at_rest(&state, &id)?;
    if state.store.has_messages(&id).map_err(e)? {
        return Err(format!(
            "{} n'a que son terminal : Willy ne peut pas lui raconter une conversation commencée sans lui.",
            agent.name
        ));
    }
    state.connections.close(&id, None);
    let branch = state.store.session(&id).map_err(e)?.branch;
    let title = agents::session_title(&agent, branch.as_deref());
    state.store.set_terminal_agent(&id, &agent.id, &title).map_err(e)?;
    super::bots::renewed(&state, &id)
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

/// Lance dans un terminal, dans le dossier de la session, l'agent CLI qui la mène, ou celui du bot
/// donné, sur la même conversation que dans le fil. Renvoie l'id du terminal. `resume` : reprendre la
/// conversation de l'agent au lieu d'en commencer une (quand Willy ne sait pas laquelle est la
/// sienne). Un CLI déjà en route est remplacé.
#[tauri::command]
pub(crate) async fn agent_open(
    app: AppHandle,
    state: S<'_>,
    session_id: String,
    bot: Option<String>,
    cols: u16,
    rows: u16,
    resume: bool,
) -> Result<String, String> {
    // Dans son terminal, un agent écrit comme il veut.
    crate::room::refuse(&state, &session_id).map_err(e)?;
    let session = state.store.session(&session_id).map_err(e)?;
    let agent_id = match &bot {
        Some(bot) => state.store.settings().and_then(|s| Ok(s.known_bot(bot)?.cli().map(String::from))).map_err(e)?,
        None => session.agent,
    };
    let agent = known(&state, &agent_id.ok_or("Aucun agent CLI à ouvrir dans un terminal ici.")?)?;
    let saved = match &bot {
        Some(bot) => state.store.memory(&session_id, bot).map_err(e)?.conversation,
        None => None,
    };
    let known = saved.is_some();
    let mut opened_now = None;
    let (conversation, resume) = match (saved, &bot) {
        (Some(conversation), _) => (conversation, true),
        (None, Some(bot)) if agents::takes_conversation(&agent) => {
            let new = uuid::Uuid::new_v4().to_string();
            opened_now = Some((bot.clone(), new.clone()));
            (new, false)
        }
        // Il n'a encore rien dit ici : la dernière conversation du dossier n'est pas la sienne.
        (None, Some(_)) => (session_id.clone(), false),
        (None, None) => (session_id.clone(), resume),
    };
    let name = agent.name.clone();
    let root = state.store.session_root(&session_id).map_err(e)?;
    // Trouver le programme peut interroger le shell de connexion : hors du fil de l'interface.
    let program = tauri::async_runtime::spawn_blocking(move || match known {
        true => agents::same_conversation(&agent, &conversation),
        false => agents::program(&agent, &conversation, resume),
    })
        .await
        .map_err(e)?
        .map_err(e)?;

    if state.is_running(&session_id) {
        return Err(format!("{name} répond dans le fil de cette session : attends la fin du tour, ou arrête-le."));
    }
    // Le terminal fait avancer la conversation : au retour dans le fil, elle sera relue.
    state.connections.close(&session_id, None);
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
    // Notée une fois le CLI lancé : sinon, l'ouverture suivante reprendrait une conversation qui n'existe pas.
    if let Some((bot, conversation)) = opened_now {
        state.store.set_conversation(&session_id, &bot, &conversation).map_err(e)?;
    }
    state.store.set_agent_started(&session_id).map_err(e)?;
    emit_status(&app, &session_id, Status::Working);
    Ok(id)
}
