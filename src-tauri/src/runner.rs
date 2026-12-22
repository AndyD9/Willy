//! Lancer un tour ou créer une session sans passer par l'interface : les commandes Tauri et le
//! superviseur (`supervise/`) passent par ici, pour que leurs tours se déroulent pareil.

use crate::agent;
use crate::bots::Bot;
use crate::rounds::{self, Call, Cue};
use crate::state::AppState;
use crate::types::*;
use crate::worktree;
use anyhow::{Result, anyhow, bail};
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// Prépare un tour du bot principal par la boucle de Willy, et marque la session comme occupée.
pub fn start(state: &Arc<AppState>, session_id: &str) -> Result<agent::Ctx> {
    let settings = state.store.session_settings(session_id)?;
    let lead = model_lead(state, session_id, &settings)?;
    start_model(state, session_id, settings, &lead, Opening::Work)
}

/// Le bot principal, s'il passe par la boucle de Willy. Refusé quand il passe par un agent CLI : ni
/// résumé, ni plan n'y ont de sens, et un agent CLI qui pilote Willy n'en pilote pas un autre.
pub fn model_lead(state: &AppState, session_id: &str, settings: &Settings) -> Result<Bot> {
    let lead = lead(state, session_id, settings)?;
    if lead.cli().is_some() {
        bail!("Cette session est menée par {}, pas par un modèle de Willy.", lead.name);
    }
    Ok(lead)
}

/// Le bot qui mène la session. Aucun quand elle appartient à un agent en terminal.
fn lead(state: &AppState, session_id: &str, settings: &Settings) -> Result<Bot> {
    let session = state.store.session(session_id)?;
    let Some(lead) = session.lead else {
        let id = session.agent.unwrap_or_default();
        bail!("{} ne se pilote que dans son terminal.", settings.agent(&id).map_or(id.as_str(), |a| a.name.as_str()));
    };
    settings.known_bot(&lead).cloned()
}

/// Un bot à qui il manque de quoi répondre (modèle, agent CLI) le dit avant que son tour commence.
pub fn check_bot(settings: &Settings, id: &str) -> Result<()> {
    let bot = settings.known_bot(id)?;
    if bot.retired {
        bail!("{} a été retiré des réglages : donne le clavier à un autre bot pour continuer.", bot.name);
    }
    match bot.cli() {
        Some(agent) => chat_agent(settings, agent).map(|_| ()),
        None if settings.clone().for_bot(id).endpoint(RoleName::Main).model.trim().is_empty() => {
            bail!("Aucun modèle choisi pour {} : ouvre les réglages.", bot.name)
        }
        None => Ok(()),
    }
}

/// Ce qui ouvre un tour.
enum Opening {
    /// L'utilisateur vient d'écrire ; ces bots répondront ensuite.
    Message(Vec<String>),
    /// C'est à ce bot de parler, en tête de la file.
    Called(Call),
    /// Un travail demandé hors de la conversation : plan, résumé.
    Work,
}

/// Un tour d'un bot à modèle.
fn start_model(state: &Arc<AppState>, session_id: &str, settings: Settings, bot: &Bot, opening: Opening) -> Result<agent::Ctx> {
    check_bot(&settings, &bot.id)?;
    begin(state, session_id, settings.for_bot(&bot.id), bot, opening)
}

/// Envoie un message de l'utilisateur, d'où qu'il l'ait écrit : il lance un tour si la session est
/// au repos, sinon il attend la fin de celui en cours. Renvoie true si un tour a été lancé.
pub fn send(state: &Arc<AppState>, session_id: &str, message: Draft) -> Result<bool> {
    if enqueue(state, session_id, &message) {
        return Ok(false);
    }
    match send_now(state, session_id, message.clone(), None) {
        Ok(()) => Ok(true),
        // Un tour vient de commencer entre-temps : le message attend sa fin.
        Err(_) if enqueue(state, session_id, &message) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Met le message en attente si un tour est en cours, à la suite de celui qui attend déjà.
fn enqueue(state: &Arc<AppState>, session_id: &str, message: &Draft) -> bool {
    let waiting = state.session(session_id, |s| {
        s.running.as_ref()?;
        let queued = s.queued.get_or_insert_default();
        // Pas encore dans le fil : chaque client l'y mettra quand il partira.
        queued.append(Draft { sent_id: None, ..message.clone() });
        Some(queued.clone())
    });
    let Some(waiting) = waiting else { return false };
    tell(state, session_id, AgentEvent::Queued { message: Some(waiting) });
    true
}

/// Retire le message qui attendait la fin du tour.
pub fn cancel_queued(state: &Arc<AppState>, session_id: &str) {
    if state.session(session_id, |s| s.queued.take()).is_some() {
        tell(state, session_id, AgentEvent::Queued { message: None });
    }
}

/// Fin d'un tour : le message qui attendait part. S'il ne peut pas, il reste au moins dans le fil,
/// avec la raison.
pub fn send_queued(state: &Arc<AppState>, session_id: &str, message: Option<Draft>) {
    let Some(message) = message else { return };
    tell(state, session_id, AgentEvent::Queued { message: None });
    if let Err(e) = send(state, session_id, message.clone()) {
        let Draft { text, attachments, .. } = message;
        tell(state, session_id, AgentEvent::UserMessage { text, attachments, images: vec![], origin: None, sent_id: None });
        not_started(state, session_id, format!("Message non envoyé : {e:#}"));
    }
}

/// Un tour annoncé n'a pas pu commencer : les clients qui l'attendaient en voient la fin et la raison.
pub fn not_started(state: &Arc<AppState>, session_id: &str, message: String) {
    tell(state, session_id, AgentEvent::Error { message });
    tell(state, session_id, AgentEvent::TurnEnd { outcome: Outcome::Failed, next: false });
    crate::room::settled(state, session_id, Outcome::Failed);
}

/// Un événement de la session hors de tout tour.
pub fn tell(state: &Arc<AppState>, session_id: &str, event: AgentEvent) {
    (state.emitter())(EventEnvelope { session_id: session_id.to_string(), parent: None, bot: None, event });
}

/// Lance le tour d'un message de l'utilisateur, ou d'`origin` : répondent les bots qu'il cite, l'un après
/// l'autre, sinon le bot principal.
fn send_now(state: &Arc<AppState>, session_id: &str, message: Draft, origin: Option<String>) -> Result<()> {
    let settings = state.store.session_settings(session_id)?;
    let lead = lead(state, session_id, &settings)?;
    let session = state.store.session(session_id)?;
    let mut called = rounds::cited(&message.text, &rounds::present(&settings, &session));
    if called.is_empty() {
        called.push(lead.id);
    }
    // Un bot cité à qui il manque de quoi répondre le dit avant que les autres se mettent au travail.
    for bot in &called {
        check_bot(&settings, bot)?;
    }
    let next = called.split_off(1);
    launch(state, session_id, settings, &called[0], Cue::Message { draft: message, origin }, Opening::Message(next))
}

/// Fin d'un tour : le bot suivant prend la parole.
pub fn next_bot(state: &Arc<AppState>, session_id: &str, call: Option<Call>) {
    let Some(call) = call else { return };
    let cue = Cue::Turn { by: call.by.clone() };
    let started = state
        .store
        .session_settings(session_id)
        .and_then(|settings| launch(state, session_id, settings, &call.bot, cue, Opening::Called(call.clone())));
    if let Err(e) = started {
        // Un message arrivé entre-temps a lancé un tour : le bot, toujours dans la file si ce message ne
        // s'adressait pas à lui, parlera à la fin de celui-là.
        let (busy, waiting) = state.session(session_id, |s| {
            let found = (s.running.is_some(), s.round.queue.front() == Some(&call));
            if !found.0 {
                s.round.queue.clear();
            }
            found
        });
        match (busy, waiting) {
            (true, _) => {}
            // Arrêté avant d'avoir commencé : les clients l'attendaient.
            (false, false) => {
                tell(state, session_id, AgentEvent::TurnEnd { outcome: Outcome::Stopped, next: false });
                crate::room::settled(state, session_id, Outcome::Stopped);
            }
            (false, true) => not_started(state, session_id, format!("{e:#}")),
        }
    }
}

/// Un tour du bot `id`, par la boucle de Willy ou par son agent CLI, dans le même fil.
fn launch(state: &Arc<AppState>, session_id: &str, settings: Settings, id: &str, cue: Cue, opening: Opening) -> Result<()> {
    let bot = settings.known_bot(id)?.clone();
    if state.agent_runs.has(session_id) {
        bail!("Un terminal de cette session est ouvert sur la même conversation : ferme-le pour continuer ici.");
    }
    let Some(agent_id) = bot.cli() else {
        let ctx = start_model(state, session_id, settings, &bot, opening)?;
        spawn(ctx, |ctx| agent::run_turn_as(ctx, cue));
        return Ok(());
    };
    let agent = chat_agent(&settings, agent_id)?.clone();
    let ctx = begin(state, session_id, settings, &bot, opening)?;
    tauri::async_runtime::spawn(crate::agents::chat_turn(ctx, agent, cue));
    Ok(())
}

/// L'agent CLI `id`, s'il sait converser dans le fil.
fn chat_agent<'a>(settings: &'a Settings, id: &str) -> Result<&'a ExternalAgent> {
    let agent = settings.agent(id).ok_or_else(|| anyhow!("agent inconnu : {id}"))?;
    if agent.chat.is_empty() {
        bail!("{} ne se pilote que dans son terminal.", agent.name);
    }
    Ok(agent)
}

/// Le contexte d'un tour de ce bot, la session marquée comme occupée.
fn begin(state: &Arc<AppState>, session_id: &str, settings: Settings, bot: &Bot, opening: Opening) -> Result<agent::Ctx> {
    let root = state.store.session_root(session_id)?;
    let session = state.store.session(session_id)?;
    // Dans un salon, personne n'a le clavier.
    let writes = !session.room && session.lead.as_deref() == Some(&bot.id);
    let cancel = CancellationToken::new();
    // Un seul tour à la fois : le jeton du tour en cours n'est jamais remplacé.
    let busy = state.session(session_id, |s| {
        if s.running.is_some() {
            return true;
        }
        match opening {
            Opening::Message(next) => s.round.open(&bot.id, next),
            // Un message passé entre-temps a pu le faire parler, ou un arrêt le faire taire.
            Opening::Called(call) if s.round.queue.front() != Some(&call) => return true,
            Opening::Called(_) => drop(s.round.queue.pop_front()),
            Opening::Work => {}
        }
        s.running = Some(cancel.clone());
        // Il n'a pas lu les fichiers que le bot d'avant connaissait.
        if s.last_bot.as_deref() != Some(&bot.id) {
            s.known_files.clear();
            s.last_bot = Some(bot.id.clone());
        }
        false
    });
    if busy {
        bail!("Willy travaille déjà dans cette session.");
    }
    Ok(agent::Ctx {
        emitter: state.emitter(),
        state: state.clone(),
        session_id: session_id.to_string(),
        bot: bot.id.clone(),
        writes,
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
/// attend dans la file de recadrage : glissé au modèle avant son étape suivante, ou à la fin du tour
/// d'un agent CLI. Renvoie true si un tour a été lancé.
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
    match send_now(state, session_id, text.as_str().into(), Some(supervisor_name(state, session_id))) {
        Ok(()) => Ok(true),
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
        not_started(state, session_id, format!("Message du superviseur non transmis : {e:#}"));
    }
}

/// Arrête le tour en cours, à la demande de l'utilisateur ou de qui pilote la session.
pub fn cancel(state: &Arc<AppState>, session_id: &str) {
    state.cancel(session_id);
    // Les recadrages en attente visaient le tour arrêté.
    state.session(session_id, |s| s.steer.clear());
}

/// Arrête la session sans rien laisser repartir : le message qui attendait reste dans le fil, marqué
/// comme non envoyé, au lieu de lancer le tour suivant.
pub fn halt(state: &Arc<AppState>, session_id: &str) {
    if let Some(Draft { text, attachments, .. }) = state.session(session_id, |s| s.queued.take()) {
        tell(state, session_id, AgentEvent::Queued { message: None });
        tell(state, session_id, AgentEvent::UserMessage { text, attachments, images: vec![], origin: None, sent_id: None });
        tell(state, session_id, AgentEvent::Notice { message: "Message non envoyé : tout a été arrêté.".into() });
    }
    cancel(state, session_id);
}

/// Arrête tout ce que fait Willy : les tours de toutes les sessions, les objectifs et la machine.
pub async fn stop_all(state: &Arc<AppState>) -> Result<()> {
    // Les objectifs d'abord : un réveil ne doit pas relancer ce qui vient de s'arrêter.
    let paused = crate::objectives::stop_all(state).await;
    for id in state.running() {
        halt(state, &id);
    }
    paused
}

/// Crée une session, isolée dans son propre worktree git si `isolated`.
pub async fn create_session(state: &Arc<AppState>, project_id: &str, isolated: bool) -> Result<Session> {
    let project = state.store.project(project_id)?;
    if isolated && !project.is_git {
        bail!("Une session isolée demande que le dossier ait son propre dépôt git.");
    }
    if project.loose && !state.store.sessions(project_id)?.is_empty() {
        bail!("Le dossier d'une session sans dossier n'en accueille pas d'autre : range-la d'abord dans Dossiers.");
    }
    let session = state.store.create_session(project_id)?;
    if isolated {
        let (data_dir, sid) = (state.data_dir.clone(), session.id.clone());
        let created =
            tauri::async_runtime::spawn_blocking(move || worktree::create(&PathBuf::from(&project.path), &data_dir, &project.name, &sid))
                .await?;
        match created {
            Ok(wt) => state.store.set_worktree(&session.id, &wt.path.to_string_lossy(), &wt.branch, &wt.base)?,
            Err(err) => {
                let _ = state.store.delete_session(&session.id);
                return Err(err);
            }
        }
    }
    state.signal("sessions", project_id);
    state.store.session(&session.id)
}

/// Une session sans dossier : Willy lui en crée un, à elle seule, dans `~/Willy/Sessions`.
pub fn create_loose_session(state: &Arc<AppState>) -> Result<Session> {
    let project = state.store.add_loose_project(&state.loose_dir, &crate::clock::stamp())?;
    let session = state.store.create_session(&project.id).inspect_err(|_| {
        let _ = state.store.drop_if_loose(&project.id);
    })?;
    state.signal("sessions", &project.id);
    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    /// Une session menée par un bot en CLI n'a pas de tour du modèle local : ni l'interface ni le
    /// superviseur ne peuvent en lancer un.
    #[test]
    fn a_session_run_by_a_cli_agent_refuses_local_turns() {
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("t.db")).unwrap();
        store.save_settings(&test_settings()).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let local = store.create_session(&project.id).unwrap();
        let cli = store.create_session(&project.id).unwrap();
        store.set_lead(&cli.id, crate::bots::LEZA).unwrap();
        let terminal = store.create_session(&project.id).unwrap();
        store.set_terminal_agent(&terminal.id, "codex", "Codex").unwrap();
        let state = Arc::new(AppState::new(store, dir.clone()));
        assert!(start(&state, &local.id).is_ok());
        let err = format!("{:#}", start(&state, &cli.id).err().unwrap());
        assert!(err.contains("menée par Léza"), "{err}");
        assert!(!state.is_running(&cli.id));
        let err = format!("{:#}", send(&state, &terminal.id, "bonjour".into()).err().unwrap());
        assert!(err.contains("Codex ne se pilote que dans son terminal"), "{err}");
        // Retiré des réglages, un bot ne répond plus ; la session attend qu'on donne le clavier.
        let mut settings = state.store.settings().unwrap();
        settings.bots.iter_mut().for_each(|b| b.retired = b.id == crate::bots::LEZA);
        state.store.save_settings(&settings).unwrap();
        let err = format!("{:#}", send(&state, &cli.id, "bonjour".into()).err().unwrap());
        assert!(err.contains("Léza a été retiré des réglages"), "{err}");
        settings.bots.iter_mut().for_each(|b| b.retired = false);
        state.store.save_settings(&settings).unwrap();
        // Son CLI tourne dans le terminal : un message dans le fil arriverait à une seconde
        // instance de la même conversation.
        state.agent_runs.start(&cli.id, "t1");
        let err = format!("{:#}", send(&state, &cli.id, "bonjour".into()).err().unwrap());
        assert!(err.contains("ferme-le pour continuer ici"), "{err}");
        assert!(!state.is_running(&cli.id));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Les modèles qu'un CLI a vraiment employés dans sa conversation, d'après son propre journal :
    /// `~/.claude/projects/*/<id>.jsonl` pour Claude Code, `~/.codex/sessions/**/rollout-*-<id>.jsonl`
    /// pour Codex.
    fn models_in_log(conversation: &str) -> Vec<String> {
        let home = crate::tools::home_dir().unwrap();
        let mut found = vec![];
        let mut dirs = vec![home.join(".claude/projects"), home.join(".codex/sessions")];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.file_name().is_some_and(|n| n.to_string_lossy().ends_with(&format!("{conversation}.jsonl"))) {
                    let text = std::fs::read_to_string(&path).unwrap();
                    for part in text.split("\"model\":\"").skip(1) {
                        let model = part.split('"').next().unwrap().to_string();
                        if !found.contains(&model) {
                            found.push(model);
                        }
                    }
                }
            }
        }
        found
    }

    /// Le vrai Claude Code (Léza) et le vrai Codex (Pélikan) répondent avec le modèle que la session leur
    /// choisit, entre deux tours, sans toucher à leurs réglages. Quatre messages très courts sur les
    /// abonnements de l'utilisateur.
    /// `cargo test real_bots_take_the_model_of_their_session -- --ignored --nocapture`
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "vrais Claude Code et Codex"]
    async fn real_bots_take_the_model_of_their_session() {
        use crate::bots::{Engine, LEZA};
        const PELIKAN: &str = "pelikan";
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let mut settings = test_settings();
        settings.bots.iter_mut().find(|b| b.id == LEZA).unwrap().engine = Engine::Cli { agent: "claude".into(), model: "haiku".into() };
        store.save_settings(&settings).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let session = store.create_session(&project.id).unwrap().id;
        store.choose_only(&session, LEZA).unwrap();
        store.invite(&session, PELIKAN).unwrap();
        let state = Arc::new(AppState::new(store, dir.clone()));

        // Codex dit quels modèles le compte propose, avant tout tour : on en prend un autre que le sien.
        let codex = state.store.settings().unwrap().agent("codex").cloned().unwrap();
        let offered = crate::agents::models(&codex).await.unwrap();
        println!("Codex propose : {offered:?}");
        assert!(offered.len() >= 2, "il faut deux modèles pour en changer : {offered:?}");

        let ask = |text: &str| {
            let (state, session, text) = (state.clone(), session.clone(), text.to_string());
            async move {
                send(&state, &session, text.as_str().into()).unwrap();
                for _ in 0..600 {
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                    if !state.session(&session, |s| s.is_busy()) {
                        let last = state.store.all_messages(&session).unwrap().pop().unwrap().message;
                        println!("[{}] {}", last.bot.unwrap_or_default(), last.content);
                        return;
                    }
                }
                panic!("le tour ne finit pas");
            }
        };
        let conversation = |bot: &str| state.store.memory(&session, bot).unwrap().conversation.expect("pas de conversation");

        ask("Réponds seulement : ok").await;
        ask("@Pélikan Réponds seulement : ok").await;
        let claude_before = models_in_log(&conversation(LEZA));
        let codex_before = models_in_log(&conversation(PELIKAN));
        println!("avant : {claude_before:?} {codex_before:?}");
        assert!(claude_before.iter().all(|m| m.contains("haiku")) && !claude_before.is_empty(), "{claude_before:?}");
        let other = offered.iter().find(|m| !codex_before.contains(m)).unwrap().clone();

        let pick = |model: &str| SessionModel { server: String::new(), model: model.into() };
        state.store.set_session_model(&session, LEZA, Some(&pick("sonnet"))).unwrap();
        state.store.set_session_model(&session, PELIKAN, Some(&pick(&other))).unwrap();
        ask("Réponds seulement : ok").await;
        ask("@Pélikan Réponds seulement : ok").await;
        let claude_after = models_in_log(&conversation(LEZA));
        let codex_after = models_in_log(&conversation(PELIKAN));
        println!("après : {claude_after:?} {codex_after:?}");
        assert!(claude_after.iter().any(|m| m.contains("sonnet")), "{claude_after:?}");
        assert!(codex_after.contains(&other), "{codex_after:?}");
        // La conversation continue chez chacun, et les réglages n'ont pas bougé.
        assert_eq!(state.store.settings().unwrap().bot(LEZA).unwrap().cli_model(), Some("haiku"));
        assert!(state.store.all_messages(&session).unwrap().iter().all(|m| !m.message.content.starts_with("Error")));
        std::fs::remove_dir_all(&dir).ok();
    }
}
