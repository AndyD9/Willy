//! Lancer un tour ou créer une session sans passer par l'interface : les commandes Tauri et le
//! superviseur (`supervise/`) passent par ici, pour que leurs tours se déroulent pareil.

use crate::agent;
use crate::state::AppState;
use crate::types::*;
use crate::worktree;
use anyhow::{bail, Result};
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// Prépare le contexte d'un tour d'agent et marque la session comme occupée.
pub fn start(state: &Arc<AppState>, session_id: &str) -> Result<agent::Ctx> {
    let root = state.store.session_root(session_id)?;
    let settings = state.store.settings()?;
    if settings.endpoint(RoleName::Main).model.trim().is_empty() {
        bail!("Aucun modèle choisi : ouvre les réglages.");
    }
    let cancel = CancellationToken::new();
    // Un seul tour à la fois : le jeton du tour en cours n'est jamais remplacé.
    let busy = state.session(session_id, |s| {
        if s.running.is_some() {
            return true;
        }
        s.running = Some(cancel.clone());
        false
    });
    if busy {
        bail!("Willy travaille déjà dans cette session.");
    }
    Ok(agent::Ctx {
        emitter: state.emitter(),
        state: state.clone(),
        session_id: session_id.to_string(),
        root,
        settings,
        cancel,
    })
}

/// Lance un tour, une fois les réglages mis d'accord avec ce que les serveurs annoncent ;
/// l'interface est prévenue s'ils ont changé.
pub fn spawn<Fut>(ctx: agent::Ctx, run: impl FnOnce(agent::Ctx) -> Fut + Send + 'static)
where
    Fut: Future<Output = ()> + Send + 'static,
{
    tauri::async_runtime::spawn(async move {
        let (ctx, changed) = agent::with_live_servers(ctx).await;
        if changed {
            ctx.state.signal("settings", "");
        }
        run(ctx).await
    });
}

/// Nom affiché pour le superviseur d'une session, s'il n'en a pas donné.
pub const DEFAULT_SUPERVISOR: &str = "le superviseur";

/// Envoie un message du superviseur : il lance un tour si la session est au repos, sinon il
/// attend dans la file de recadrage, glissé au modèle avant son étape suivante. Renvoie true
/// si un tour a été lancé.
pub fn supervisor_message(state: &Arc<AppState>, session_id: &str, text: String) -> Result<bool> {
    let queued = state.session(session_id, |s| {
        if s.running.is_some() {
            s.steer.push(text.clone());
        }
        s.running.is_some()
    });
    if queued {
        return Ok(false);
    }
    match start(state, session_id) {
        Ok(ctx) => {
            let origin = supervisor_name(state, session_id);
            spawn(ctx, move |ctx| agent::run_turn_as(ctx, text, vec![], Some(origin)));
            Ok(true)
        }
        // Un tour vient de commencer entre-temps : le message attend dans la file.
        Err(_) if state.is_running(session_id) => {
            state.session(session_id, |s| s.steer.push(text));
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

/// Nom à afficher pour le superviseur de la session.
pub fn supervisor_name(state: &AppState, session_id: &str) -> String {
    state.store.session(session_id).ok().and_then(|s| s.supervisor).unwrap_or_else(|| DEFAULT_SUPERVISOR.into())
}

/// Messages du superviseur restés dans la file à la fin d'un tour : ils lancent le suivant.
pub fn follow_up(state: &Arc<AppState>, session_id: &str, texts: Vec<String>) {
    if texts.is_empty() || !state.interactive {
        return;
    }
    if let Err(e) = supervisor_message(state, session_id, texts.join("\n\n")) {
        let message = format!("Message du superviseur non transmis : {e:#}");
        (state.emitter())(EventEnvelope {
            session_id: session_id.to_string(),
            parent: None,
            event: AgentEvent::Error { message },
        });
    }
}

/// Crée une session, isolée dans son propre worktree git si `isolated`.
pub async fn create_session(state: &Arc<AppState>, project_id: &str, isolated: bool) -> Result<Session> {
    let session = state.store.create_session(project_id)?;
    if isolated {
        let project = state.store.project(project_id)?;
        let (data_dir, sid) = (state.data_dir.clone(), session.id.clone());
        let created = tauri::async_runtime::spawn_blocking(move || {
            worktree::create(&PathBuf::from(&project.path), &data_dir, &project.name, &sid)
        })
        .await?;
        match created {
            Ok(wt) => state.store.set_worktree(&session.id, &wt.path.to_string_lossy(), &wt.branch, &wt.base)?,
            Err(err) => {
                let _ = state.store.delete_session(&session.id);
                return Err(err);
            }
        }
    }
    state.store.session(&session.id)
}
