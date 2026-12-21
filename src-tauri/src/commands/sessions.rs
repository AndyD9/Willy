//! Sessions : création (isolée ou non), suppression, modifications, contenu affiché.

use super::{apart, e, S};
use crate::state::AppState;
use crate::terminal::Terminals;
use crate::types::*;
use crate::{agent, tools, worktree};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::State;

#[tauri::command]
pub(crate) fn list_sessions(state: S, project_id: String) -> Result<Vec<Session>, String> {
    state.store.sessions(&project_id).map_err(e)
}

/// `isolated` : la session travaille dans son propre worktree git, sur sa propre branche.
/// `bot` : elle est menée par ce bot au lieu du bot par défaut.
#[tauri::command]
pub(crate) async fn create_session(
    state: S<'_>,
    project_id: String,
    isolated: bool,
    bot: Option<String>,
) -> Result<Session, String> {
    let Some(bot) = bot else {
        return crate::runner::create_session(&state, &project_id, isolated).await.map_err(e);
    };
    // Le bot est vérifié avant de créer la session (et son worktree).
    crate::runner::check_bot(&state.store.settings().map_err(e)?, &bot).map_err(e)?;
    let session = crate::runner::create_session(&state, &project_id, isolated).await.map_err(e)?;
    led_by(&state, &session, &bot)
}

/// Une session sans dossier : Willy lui en crée un dans `~/Willy/Sessions`. `bot` : comme pour
/// `create_session`.
#[tauri::command]
pub(crate) fn create_loose_session(state: S, bot: Option<String>) -> Result<Session, String> {
    if let Some(bot) = &bot {
        crate::runner::check_bot(&state.store.settings().map_err(e)?, bot).map_err(e)?;
    }
    let session = crate::runner::create_loose_session(&state).map_err(e)?;
    match bot {
        Some(bot) => led_by(&state, &session, &bot),
        None => Ok(session),
    }
}

/// La session neuve est menée par `bot`, seul présent, au lieu du bot par défaut.
fn led_by(state: &S, session: &Session, bot: &str) -> Result<Session, String> {
    state.store.choose_only(&session.id, bot).map_err(e)?;
    super::bots::renewed(state, &session.id)
}

/// Lance la même demande chez plusieurs bots, une session isolée par bot : voir `batch.rs`.
#[tauri::command]
pub(crate) async fn launch_batch(
    state: S<'_>,
    project_id: String,
    bots: Vec<String>,
    message: Draft,
) -> Result<Vec<Session>, String> {
    crate::batch::launch(&state, &project_id, bots, message).await.map_err(e)
}

/// Garde le travail d'une session isolée : fusionne sa branche dans la branche courante du projet.
#[tauri::command]
pub(crate) async fn keep_session(state: S<'_>, id: String) -> Result<crate::batch::Kept, String> {
    crate::batch::keep(&state, &id).await.map_err(e)
}

#[tauri::command]
pub(crate) async fn delete_session(
    state: S<'_>,
    terms: State<'_, Terminals>,
    id: String,
) -> Result<(), String> {
    halt(&state, &terms, &id)?;
    let session = state.store.session(&id).map_err(e)?;
    if let Some(wt) = session.worktree.clone() {
        let project = state.store.project(&session.project_id).map_err(e)?;
        tauri::async_runtime::spawn_blocking(move || worktree::remove(&PathBuf::from(project.path), &PathBuf::from(wt)))
            .await
            .map_err(e)?
            .map_err(e)?;
    }
    state.store.delete_session(&id).map_err(e)?;
    state.store.drop_if_loose(&session.project_id).map_err(e)?;
    // Un objectif disparaît avec sa conversation.
    state.objectives.with(&state.data_dir, |l| l.retain(|o| o.session_id != id));
    state.signal("objectives", "");
    state.forget(&id);
    state.signal("sessions", &session.project_id);
    Ok(())
}

/// Arrête tout ce qui travaille dans une session qu'on va supprimer : son tour, son CLI, ses agents.
pub(super) fn halt(state: &Arc<AppState>, terms: &Terminals, id: &str) -> Result<(), String> {
    state.cancel(id);
    // Le salon supprimé, plus personne ne suit les sessions de son superviseur.
    if state.store.session(id).map_err(e)?.overseer.is_some() {
        crate::room::overseer::appoint(state, id, None).map_err(e)?;
    }
    if let Some(term) = state.agent_runs.remove(id) {
        terms.close(&term);
    }
    state.connections.close(id, None);
    Ok(())
}

/// Une image renvoyée par un outil de la session (voir `images`), en octets.
#[tauri::command]
pub(crate) fn read_image(state: S, session_id: String, name: String) -> Result<tauri::ipc::Response, String> {
    crate::images::read(&state.data_dir, &session_id, &name).map(tauri::ipc::Response::new).map_err(e)
}

/// Modifications de la session : par rapport à son point de départ si elle est isolée,
/// sinon par rapport au dernier commit. None si le dossier n'est pas un dépôt git.
#[tauri::command]
pub(crate) async fn session_changes(state: S<'_>, id: String) -> Result<Option<worktree::Changes>, String> {
    changes(&state, &id).await.map_err(e)
}

pub(crate) async fn changes(state: &AppState, id: &str) -> anyhow::Result<Option<worktree::Changes>> {
    let (root, base) = state.compared(id)?;
    tauri::async_runtime::spawn_blocking(move || {
        if !worktree::is_repo(&root) {
            return Ok(None);
        }
        worktree::changes(&root, &base).map(Some)
    })
    .await?
}

#[tauri::command]
pub(crate) async fn session_diff(state: S<'_>, id: String) -> Result<String, String> {
    diff(&state, &id).await.map_err(e)
}

pub(crate) async fn diff(state: &AppState, id: &str) -> anyhow::Result<String> {
    let (root, base) = state.compared(id)?;
    tauri::async_runtime::spawn_blocking(move || worktree::diff(&root, &base)).await?
}

/// Change le mode d'autorisation d'une session ; il devient aussi celui des prochaines sessions.
#[tauri::command]
pub(crate) fn set_session_mode(state: S, id: String, mode: String) -> Result<(), String> {
    if !["manual", "auto", "full", "yolo"].contains(&mode.as_str()) {
        return Err(format!("mode inconnu : {mode}"));
    }
    state.store.set_session_mode(&id, &mode).map_err(e)?;
    changed(&state, &id);
    Ok(())
}

/// La session a changé : les clients relisent la liste de son projet.
fn changed(state: &S, id: &str) {
    if let Ok(session) = state.store.session(id) {
        state.signal("sessions", &session.project_id);
    }
}

#[tauri::command]
pub(crate) fn rename_session(state: S, id: String, title: String) -> Result<(), String> {
    state.store.rename_session(&id, &title).map_err(e)?;
    changed(&state, &id);
    Ok(())
}

#[derive(Serialize)]
pub(crate) struct SessionData {
    messages: Vec<StoredMessage>,
    plan: Vec<TodoItem>,
    /// Passages épinglés par l'utilisateur.
    pins: Vec<String>,
    /// Fichiers modifiés dans la session dont celle-ci est la suite.
    carried_files: Vec<String>,
    running: bool,
    /// Le bot dont c'est le tour.
    bot: Option<String>,
    /// Ce qui n'est pas encore en base : réponse en cours d'écriture, demandes d'accord, erreur du
    /// dernier tour. À rejouer après `messages`, puis les événements de numéro supérieur à `seq`.
    live: Vec<EventEnvelope>,
    pub(crate) seq: u64,
    /// Message qui partira à la fin du tour.
    queued: Option<Draft>,
    /// Fichiers d'instructions lus pour cette session : celui du projet, celui de tous les projets.
    instructions: agent::Instructions,
    usage: Option<ContextUsage>,
    /// Tokens consommés, bot par bot.
    spent: Vec<crate::store::Spent>,
    /// Dans un salon, les sessions que les bots y ont proposées.
    proposals: Vec<crate::store::Proposal>,
    /// Agent CLI qui pilote la session, s'il y en a un.
    supervision: Option<crate::supervise::Supervision>,
}

#[tauri::command]
pub(crate) async fn get_session_data(state: S<'_>, id: String) -> Result<SessionData, String> {
    apart(&state, move |state| {
        session_data(state, &id).map_err(e)
    })
    .await
}

/// Tout ce qu'il faut pour afficher une session, même en plein tour.
pub(crate) fn session_data(state: &Arc<AppState>, id: &str) -> anyhow::Result<SessionData> {
    let root = state.store.session_root(id)?;
    let settings = state.store.session_settings(id)?;
    let (now, messages, proposals) = state.recorded(|| (state.feed.snapshot(id), state.store.all_messages(id), state.store.proposals(id)));
    Ok(SessionData {
        messages: messages?,
        live: now.live,
        seq: now.seq,
        queued: state.session(id, |s| s.queued.clone()),
        plan: state.store.plan(id)?,
        pins: state.store.pins(id)?,
        carried_files: state.store.carried_files(id)?,
        running: state.is_running(id),
        bot: state.session(id, |s| s.last_bot.clone().filter(|_| s.running.is_some())),
        instructions: agent::instructions_state(&root),
        usage: agent::estimate_usage(state, id, &root, &settings).ok(),
        spent: state.store.spent(id)?,
        proposals: proposals?,
        supervision: crate::supervise::supervision_of(state, id),
    })
}

/// Sessions où un tour est en cours, qu'elles soient ouvertes dans l'interface ou non.
#[tauri::command]
pub(crate) fn running_sessions(state: S) -> Vec<String> {
    state.running()
}

/// Ouvre dans l'éditeur par défaut le fichier d'instructions de la session, ou celui de tous les
/// projets (`global`), en le créant s'il n'existe pas. Renvoie l'état des deux fichiers.
#[tauri::command]
pub(crate) fn open_instructions(state: S, session_id: String, global: bool) -> Result<agent::Instructions, String> {
    let root = state.store.session_root(&session_id).map_err(e)?;
    let path = if global { agent::ensure_global_instructions_file() } else { agent::ensure_instructions_file(&root) }.map_err(e)?;
    tauri_plugin_opener::open_path(&path, None::<&str>).map_err(e)?;
    Ok(agent::instructions_state(&root))
}

/// État des fichiers d'instructions d'une session, relu quand l'utilisateur revient de son éditeur.
#[tauri::command]
pub(crate) fn instructions_state(state: S, session_id: String) -> Result<agent::Instructions, String> {
    Ok(agent::instructions_state(&state.store.session_root(&session_id).map_err(e)?))
}

/// Sessions dont un message contient tous les mots cherchés (⌘K).
#[tauri::command]
pub(crate) async fn search_messages(state: S<'_>, query: String) -> Result<Vec<crate::store::MessageHit>, String> {
    apart(&state, move |state| {
        state.store.search_messages(&query, 20).map_err(e)
    })
    .await
}

/// Chemins du dossier de la session qui correspondent à la saisie (pièces jointes).
#[tauri::command]
pub(crate) async fn search_files(state: S<'_>, session_id: String, query: String) -> Result<Vec<String>, String> {
    let root = state.store.session_root(&session_id).map_err(e)?;
    tauri::async_runtime::spawn_blocking(move || tools::search_paths(&root, &query))
        .await
        .map_err(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_llm::{MockLlm, Reply};
    use crate::store::Store;

    /// Un client arrive en plein tour, une demande d'accord affichée : il a tout, et la suite
    /// s'ajoute à ce qu'il a lu.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_session_read_during_a_turn_is_complete() {
        let mock = MockLlm::start(|_req, n| {
            if n == 0 { Reply::call("bash", serde_json::json!({"command": "echo bonjour"})) } else { Reply::text("Fait.") }
        })
        .await;
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let id = store.create_session(&project.id).unwrap().id;
        let settings = Settings { permission_mode: "manual".into(), ..Settings::single("openai", &mock.url, "mock", 32768) };
        store.save_settings(&settings).unwrap();
        let state = Arc::new(AppState::new(store, dir.clone()));
        crate::runner::send(&state, &id, "Lance-le.".into()).unwrap();
        while state.feed.asks(&id).is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        crate::runner::send(&state, &id, "Puis résume.".into()).unwrap();

        let data = session_data(&state, &id).unwrap();
        assert!(data.running);
        assert_eq!(state.running(), std::slice::from_ref(&id));
        assert_eq!(data.queued.unwrap().text, "Puis résume.");
        let roles: Vec<&str> = data.messages.iter().map(|m| m.message.role.as_str()).collect();
        assert_eq!(roles, ["user", "assistant"]);
        let call = &data.messages[1].message.tool_calls[0].id;
        let Some(AgentEvent::PermissionRequest { call: asked_by, detail, request_id, .. }) = data.live.last().map(|e| &e.event) else {
            panic!("pas de demande d'accord : {:?}", data.live)
        };
        assert_eq!((asked_by.as_ref(), detail.as_str()), (Some(call), "echo bonjour"));

        // La réponse et la suite portent des numéros plus grands : rien n'est rejoué deux fois.
        let next: Arc<std::sync::Mutex<Vec<u64>>> = Arc::default();
        let sink = next.clone();
        let _link = state.feed.subscribe(Box::new(move |e| sink.lock().unwrap().push(e.seq)));
        let tx = state.pending.lock().unwrap().remove(request_id).unwrap();
        tx.send(crate::state::Decision::from_user(crate::state::Verdict::Allow)).unwrap();
        while state.is_running(&id) {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert_eq!(next.lock().unwrap().first(), Some(&(data.seq + 1)));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Relue sans arrêt pendant que l'agent écrit : chaque réponse est soit enregistrée, soit en
    /// cours d'écriture, jamais les deux ni aucune.
    #[test]
    fn a_reply_is_never_read_twice_nor_missed() {
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let id = store.create_session(&project.id).unwrap().id;
        let state = Arc::new(AppState::new(store, dir.clone()));
        let ctx = crate::agent::Ctx {
            emitter: state.emitter(),
            state: state.clone(),
            session_id: id.clone(),
            bot: crate::bots::ZABRICO.into(),
            writes: true,
            root: dir.clone(),
            settings: Settings::default(),
            cancel: Default::default(),
        };
        std::thread::scope(|s| {
            let writer = s.spawn(|| {
                for n in 0..300 {
                    ctx.emit(None, AgentEvent::TextDelta { text: n.to_string() });
                    let reply = Message { role: "assistant".into(), content: n.to_string(), ..Default::default() };
                    ctx.record(None, &reply, AgentEvent::AssistantEnd).unwrap();
                }
            });
            while !writer.is_finished() {
                let data = session_data(&state, &id).unwrap();
                let live = data.live.iter().filter_map(|e| if let AgentEvent::TextDelta { text } = &e.event { Some(text.clone()) } else { None });
                let seen: Vec<String> = data.messages.into_iter().map(|m| m.message.content).chain(live).collect();
                assert_eq!(seen, (0..seen.len()).map(|n| n.to_string()).collect::<Vec<_>>());
            }
        });
        std::fs::remove_dir_all(&dir).ok();
    }
}
