//! Une demande, plusieurs moteurs : la même demande part en même temps dans une session isolée par
//! moteur (le modèle local, des agents CLI), on compare ce que chacun a fait, et on garde le
//! meilleur en fusionnant sa branche. Les sessions lancées ensemble forment un lot (`Session.batch`).
//!
//! Seuls les moteurs qui conversent dans le fil peuvent en faire partie : le modèle local et les
//! agents CLI en mode chat. Un agent qui n'a que son terminal attend qu'on lui tape la demande.

use crate::state::AppState;
use crate::types::*;
use crate::{runner, worktree};
use anyhow::{bail, Result};
use serde::Serialize;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

/// Lance la demande sur chaque moteur (None = le modèle local), chacun dans sa session isolée.
/// Renvoie les sessions du lot, dans l'ordre des moteurs.
pub async fn launch(
    state: &Arc<AppState>,
    project_id: &str,
    engines: Vec<Option<String>>,
    text: String,
    attachments: Vec<String>,
) -> Result<Vec<Session>> {
    let settings = state.store.settings()?;
    if engines.len() < 2 {
        bail!("Choisis au moins deux moteurs à comparer.");
    }
    if engines.iter().collect::<HashSet<_>>().len() != engines.len() {
        bail!("Chaque moteur ne peut être choisi qu'une fois.");
    }
    // Tout est vérifié avant de créer la première session (et son worktree).
    for engine in &engines {
        match engine {
            None if settings.endpoint(RoleName::Main).model.trim().is_empty() => {
                bail!("Aucun modèle local choisi : ouvre les réglages.")
            }
            None => {}
            Some(id) => {
                let agent = settings.agent(id).ok_or_else(|| anyhow::anyhow!("agent inconnu : {id}"))?;
                if agent.chat.is_empty() {
                    bail!("{} ne se pilote que dans son terminal : il ne peut pas recevoir la demande tout seul.", agent.name);
                }
            }
        }
    }
    let project = state.store.project(project_id)?;
    let repo = PathBuf::from(&project.path);
    if !tauri::async_runtime::spawn_blocking(move || worktree::is_repo(&repo)).await? {
        bail!("Comparer plusieurs moteurs demande un dépôt git : chacun travaille sur sa propre branche.");
    }

    let batch = uuid::Uuid::new_v4().to_string();
    let mut sessions: Vec<Session> = Vec::new();
    for engine in &engines {
        match create(state, project_id, &batch, engine.as_deref()).await {
            Ok(session) => sessions.push(session),
            Err(err) => {
                // Rien n'a encore été demandé à personne : le lot entier est défait.
                for s in sessions {
                    discard(state, &project.path, s).await;
                }
                return Err(err);
            }
        }
    }
    for session in &sessions {
        if let Err(err) = runner::send(state, &session.id, text.clone(), attachments.clone()) {
            // Les autres moteurs partent quand même ; celui-ci dit pourquoi dans son fil.
            (state.emitter())(EventEnvelope {
                session_id: session.id.clone(),
                parent: None,
                event: AgentEvent::Error { message: format!("{err:#}") },
            });
        }
    }
    Ok(sessions)
}

async fn create(state: &Arc<AppState>, project_id: &str, batch: &str, engine: Option<&str>) -> Result<Session> {
    let session = runner::create_session(state, project_id, true).await?;
    state.store.set_batch(&session.id, batch)?;
    if engine.is_some() {
        state.store.set_agent(&session.id, engine, None)?;
    }
    state.store.session(&session.id)
}

async fn discard(state: &Arc<AppState>, project_path: &str, session: Session) {
    if let Some(wt) = session.worktree {
        let repo = PathBuf::from(project_path);
        let _ = tauri::async_runtime::spawn_blocking(move || worktree::remove(&repo, &PathBuf::from(wt))).await;
    }
    let _ = state.store.delete_session(&session.id);
}

/// Ce que « Garder celle-ci » a fait.
#[derive(Serialize)]
pub struct Kept {
    /// Branche de la session, fusionnée…
    pub branch: String,
    /// …dans cette branche du projet.
    pub into: String,
    /// Les autres sessions du lot, que l'on peut maintenant supprimer.
    pub others: Vec<Session>,
}

/// Garde le travail d'une session isolée : son travail en cours est commité sur sa branche, puis
/// la branche est fusionnée dans la branche courante du projet. En cas de conflit rien ne change
/// dans le projet.
pub async fn keep(state: &Arc<AppState>, session_id: &str) -> Result<Kept> {
    let session = state.store.session(session_id)?;
    let (Some(wt), Some(branch)) = (session.worktree.clone(), session.branch.clone()) else {
        bail!("Cette session n'est pas isolée : son travail est déjà dans le dossier du projet.");
    };
    if state.is_running(session_id) || state.agent_runs.has(session_id) {
        bail!("Attends la fin du tour avant de garder ce travail.");
    }
    let project = state.store.project(&session.project_id)?;
    let title = session.title.clone();
    let merged = branch.clone();
    let into = tauri::async_runtime::spawn_blocking(move || -> Result<String> {
        worktree::commit_all(&PathBuf::from(wt), &title)?;
        worktree::merge(&PathBuf::from(&project.path), &merged, &format!("Fusion de {merged} : {title}"))
    })
    .await??;
    let others = match &session.batch {
        Some(batch) => state.store.batch_sessions(batch)?.into_iter().filter(|s| s.id != session.id).collect(),
        None => vec![],
    };
    Ok(Kept { branch, into, others })
}

#[cfg(test)]
mod tests;
