//! Le salon d'un projet : une session où l'utilisateur discute avec ses bots, et où personne ne modifie
//! de fichier. Pour qu'un travail se fasse, un bot propose une session (`propose_session`) : ce qu'il
//! faut faire, qui écrit, qui relit. Rien ne part sans l'utilisateur, qui la lance, la retouche ou
//! l'ignore ; quand elle a fini, des nouvelles en arrivent dans le salon.
//!
//! - `propose` : l'outil, le même pour tous les bots. Un bot à modèle l'a avec les siens, un bot en CLI
//!   par le serveur MCP de `desk.rs` ;
//! - `launch` : la session, ses bots, et la demande ;
//! - `settled` : ce qu'elle a donné, dit dans le salon dès que personne n'y parle ;
//! - `overseer.rs` : le bot que l'utilisateur a nommé superviseur lance ses sessions sans attendre.

use crate::bots::Bot;
use crate::rounds::names;
use crate::runner::{self, tell};
use crate::state::AppState;
use crate::store::{ASSISTANT_PROJECT, Choice, Plan, Proposal};
use crate::text::fold;
use crate::tools::clip;
use crate::types::*;
use crate::worktree;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

pub mod desk;
pub mod overseer;
#[cfg(test)]
mod tests;

/// L'outil qui propose une session.
pub const PROPOSE: &str = "propose_session";
/// Propositions sans réponse au plus dans un salon : au-delà, l'utilisateur ne s'y retrouve plus.
const MOST_OPEN: usize = 5;
const TITLE_CHARS: usize = 80;
/// Ce qui est gardé de la réponse de chaque bot dans les nouvelles d'une session.
const ANSWER_CHARS: usize = 3_000;

// ---------- le salon ----------

/// Le salon du projet, créé à sa première ouverture avec tous les bots prêts à répondre.
pub fn open(state: &Arc<AppState>, project_id: &str) -> Result<Session> {
    if project_id == ASSISTANT_PROJECT {
        bail!("L'Assistant n'a pas de salon.");
    }
    let store = &state.store;
    if store.project(project_id)?.loose {
        bail!("Une session sans dossier n'a pas de salon : range-la d'abord dans Dossiers.");
    }
    if let Some(room) = store.room(project_id)? {
        // Des nouvelles ont pu rester en attente si Willy a été quitté pendant qu'un bot y parlait.
        deliver(state, &room.id)?;
        return Ok(room);
    }
    let settings = store.settings()?;
    let room = store.create_room(project_id)?;
    for bot in settings.active_bots().filter(|b| is_ready(&settings, b)) {
        store.invite(&room.id, &bot.id)?;
    }
    state.signal("sessions", project_id);
    store.session(&room.id)
}

/// Le bot a de quoi répondre : un modèle, ou son CLI installé.
fn is_ready(settings: &Settings, bot: &Bot) -> bool {
    let installed = |agent: &str| settings.agent(agent).is_some_and(|a| crate::agents::find(&a.command).is_some());
    runner::check_bot(settings, &bot.id).is_ok() && bot.cli().is_none_or(installed)
}

/// Pour ce qui n'a de sens que dans une session où l'on travaille.
pub fn refuse(state: &AppState, session_id: &str) -> Result<()> {
    if state.store.session(session_id)?.room {
        bail!("Le salon sert à discuter : ouvre une session pour ça.");
    }
    Ok(())
}

/// Ce que ce bot doit savoir du salon (voir `rounds::situation`).
pub fn manners(settings: &Settings, room: &Session, bot: &str) -> String {
    if let Some(overseer) = room.overseer.as_ref().filter(|o| o.bot == bot) {
        return overseer::manners(settings, overseer);
    }
    format!(
        "This is the project's room: the user talks here with their bots about the project, and nobody changes files or runs \
         commands. Your tools only read: look, check and advise. When the discussion leads to work worth doing, offer it with \
         the {PROPOSE} tool: a separate session where one bot writes and others review. It starts only if the user accepts, and \
         its result comes back here. Offer one when the user wants something done, not for a mere question."
    )
}

// ---------- proposer ----------

/// Les outils de ce bot dans ce salon, en plus de ceux qui lisent.
pub fn specs(room: &Session, bot: &str) -> Vec<Value> {
    match room.overseer.as_ref().filter(|o| o.bot == bot) {
        Some(o) => overseer::specs(o.answers),
        None => vec![propose_spec()],
    }
}

/// Tous les outils qui n'existent que dans un salon.
pub fn every_spec() -> Vec<Value> {
    overseer::specs(true).into_iter().chain([propose_spec()]).collect()
}

fn propose_spec() -> Value {
    crate::tools::spec(PROPOSE, DESCRIPTION, parameters())
}

/// Le bot appelle un outil du salon, d'où qu'il lui vienne. En boîte : une session lancée d'ici a des tours
/// qui reviennent ici.
pub fn call<'a>(
    state: &'a Arc<AppState>,
    room: &'a str,
    bot: &'a str,
    tool: &'a str,
    args: &'a Value,
) -> Pin<Box<dyn Future<Output = Result<String>> + Send + 'a>> {
    Box::pin(async move {
        // Relus à chaque appel : l'utilisateur a pu changer de superviseur pendant le tour.
        let session = state.store.session(room)?;
        if !session.room || !specs(&session, bot).iter().any(|s| s["function"]["name"] == tool) {
            bail!("unknown tool: {tool}");
        }
        let mut args = args.clone();
        crate::tools::validate_args(tool, &mut args)?;
        match tool {
            PROPOSE => propose(state, room, bot, &args),
            _ => overseer::call(state, room, bot, tool, &args).await,
        }
    })
}

const DESCRIPTION: &str = "Offer the user a separate session to get a piece of work done in this project. Nothing starts until the \
    user accepts. Use it once per piece of work, when you know what should be done.";

fn parameters() -> Value {
    json!({
        "type": "object",
        "properties": {
            "title": {"type": "string", "description": "What the session will do, in 3 to 8 words, in the user's language."},
            "task": {
                "type": "string",
                "description": "The full request, in the user's language. The bots of the session have not read this conversation: say \
                    what to do, where (paths relative to the project, never absolute: the session works on its own copy, made from the last \
                    commit), what was decided here, and how to check the result."
            },
            "keyboard": {"type": "string", "description": "Name of the bot that will write. Default: the user's usual bot."},
            "reviewers": {"type": "array", "items": {"type": "string"}, "description": "Names of the bots that will review \
                afterwards, in order. Each one takes time and may cost the user: none for a small job, one for the rest, more only if the user asks."}
        },
        "required": ["title", "task"]
    })
}

/// Le bot de ce nom, parmi ceux qui ne sont pas retirés.
fn named<'a>(settings: &'a Settings, name: &str) -> Result<&'a Bot> {
    let wanted = fold(name.trim().trim_start_matches('@'));
    settings.active_bots().find(|b| fold(b.name.trim()) == wanted || b.id == wanted).ok_or_else(|| {
        let known: Vec<&str> = settings.active_bots().map(|b| b.name.as_str()).collect();
        anyhow!("unknown bot: {name}. Available: {}", known.join(", "))
    })
}

/// Ce plan peut-il partir ? Chaque bot a de quoi répondre, celui qui écrit a des outils, et aucun n'y
/// est deux fois.
fn check(settings: &Settings, plan: &Plan) -> Result<()> {
    if plan.title.trim().is_empty() || plan.task.trim().is_empty() {
        bail!("Il faut un titre et une demande.");
    }
    for (i, bot) in plan.reviewers.iter().enumerate() {
        if *bot == plan.lead || plan.reviewers[..i].contains(bot) {
            bail!("{} ne peut être choisi qu'une fois.", settings.bot_name(bot));
        }
    }
    for bot in std::iter::once(&plan.lead).chain(&plan.reviewers) {
        runner::check_bot(settings, bot)?;
    }
    if !uses_tools(settings, &plan.lead)? {
        bail!("Le modèle de {} ne sait pas appeler d'outils : il ne peut pas écrire.", settings.bot_name(&plan.lead));
    }
    Ok(())
}

fn uses_tools(settings: &Settings, bot: &str) -> Result<bool> {
    Ok(settings.known_bot(bot)?.cli().is_some() || !settings.clone().for_bot(bot).endpoint(RoleName::Main).chat_only)
}

/// `propose_session`, appelé par `bot`.
fn propose(state: &Arc<AppState>, room: &str, bot: &str, args: &Value) -> Result<String> {
    let settings = state.store.settings()?;
    Ok(offer(state, room, bot, plan(&settings, args)?)?.told(&settings, ""))
}

/// La session que décrivent ces arguments (`parameters`), si elle peut partir.
fn plan(settings: &Settings, args: &Value) -> Result<Plan> {
    let text = |key: &str| args[key].as_str().unwrap_or_default().trim().to_string();
    let lead = match text("keyboard") {
        name if name.is_empty() => settings.default_bot(),
        name => named(settings, &name)?,
    };
    let reviewers = args["reviewers"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|n| !n.trim().is_empty());
    let reviewers = reviewers.map(|name| named(settings, name).map(|b| b.id.clone())).collect::<Result<_>>()?;
    let plan = Plan { title: text("title").chars().take(TITLE_CHARS).collect(), task: text("task"), lead: lead.id.clone(), reviewers };
    check(settings, &plan)?;
    Ok(plan)
}

/// Montre cette session à l'utilisateur, qui décidera.
fn offer(state: &Arc<AppState>, room: &str, bot: &str, plan: Plan) -> Result<Proposal> {
    if state.store.proposals(room)?.iter().filter(|p| p.state == Choice::Open).count() >= MOST_OPEN {
        bail!("{MOST_OPEN} proposals already wait for the user's answer: let them decide first.");
    }
    add(state, room, bot, plan)
}

/// Note cette session parmi celles du salon, et l'annonce.
fn add(state: &Arc<AppState>, room: &str, bot: &str, plan: Plan) -> Result<Proposal> {
    let proposal = Proposal {
        id: uuid::Uuid::new_v4().to_string(),
        room: room.into(),
        bot: bot.into(),
        plan,
        state: Choice::Open,
        session: None,
        outcome: None,
        files: None,
    };
    state.store.add_proposal(&proposal)?;
    announce(state, &proposal.id)
}

impl Proposal {
    /// Ce qu'en apprend le bot qui la fait, et pourquoi elle attend (`why`). Commence par `[proposal <id>]` :
    /// l'interface y met la carte.
    fn told(&self, settings: &Settings, why: &str) -> String {
        let reviewers = match names(settings, &self.plan.reviewers) {
            reviewers if reviewers.is_empty() => String::new(),
            reviewers => format!(", reviewed by {reviewers}"),
        };
        format!(
            "[proposal {}] {why}{}The user now sees this offer: \"{}\", written by {}{reviewers}. Nothing has started, and it is up to \
             them: do not do the work here and do not offer it again. Tell them in a sentence that it waits for them, and end your answer.",
            self.id,
            if why.is_empty() { "" } else { " " },
            self.plan.title,
            settings.bot_name(&self.plan.lead),
        )
    }
}

/// La proposition est nouvelle, ou a changé.
fn announce(state: &Arc<AppState>, id: &str) -> Result<Proposal> {
    let proposal = state.store.proposal(id)?;
    tell(state, &proposal.room, AgentEvent::Proposal { proposal: proposal.clone().into() });
    Ok(proposal)
}

// ---------- choisir ----------

/// L'utilisateur ne veut pas de cette session.
pub fn ignore(state: &Arc<AppState>, id: &str) -> Result<Proposal> {
    let proposal = state.store.proposal(id)?;
    state.store.choose_proposal(id, Choice::Ignored, &proposal.plan)?;
    announce(state, id)
}

/// Lance la session proposée, telle quelle ou comme l'utilisateur l'a retouchée (`plan`) : sur sa propre
/// branche si le projet est sous git, avec les bots choisis. Celui qui écrit répond d'abord, les autres
/// relisent l'un après l'autre. Proposée par le superviseur du salon, c'est lui qui la suit.
pub async fn launch(state: &Arc<AppState>, id: &str, plan: Option<Plan>) -> Result<Session> {
    let store = &state.store;
    let proposal = store.proposal(id)?;
    let plan = plan.unwrap_or(proposal.plan);
    let settings = store.settings()?;
    check(&settings, &plan)?;
    let project = store.session(&proposal.room)?.project_id;
    // D'abord le choix : un deuxième clic ne lance pas une deuxième session.
    if !store.choose_proposal(id, Choice::Launched, &plan)? {
        bail!("Tu as déjà répondu à cette proposition.");
    }
    let session = match prepare(state, &project, &plan).await {
        Ok(session) => session,
        Err(e) => {
            store.set_proposal_session(id, None)?;
            announce(state, id)?;
            return Err(e);
        }
    };
    store.set_proposal_session(id, Some(&session.id))?;
    let overseer = overseer::current(state, &proposal.room).filter(|o| o.bot == proposal.bot);
    if let Some(overseer) = &overseer {
        store.set_supervisor(&session.id, settings.bot_name(&overseer.bot))?;
        // Rien de ce qu'il pilote ne se passe de tout accord, même si l'utilisateur travaille ainsi.
        if matches!(settings.permission_mode.as_str(), "full" | "yolo") {
            store.pin_session_mode(&session.id, "auto")?;
        }
    }
    announce(state, id)?;
    state.signal("sessions", &project);
    let request = request(&settings, &plan);
    let sent = match overseer {
        Some(_) => runner::supervisor_message(state, &session.id, request),
        None => runner::send(state, &session.id, request.as_str().into()),
    };
    if let Err(e) = sent {
        runner::not_started(state, &session.id, format!("{e:#}"));
    }
    store.session(&session.id)
}

async fn prepare(state: &Arc<AppState>, project: &str, plan: &Plan) -> Result<Session> {
    let store = &state.store;
    let session = runner::create_session(state, project, store.project(project)?.is_git).await?;
    store.choose_only(&session.id, &plan.lead)?;
    for bot in &plan.reviewers {
        store.invite(&session.id, bot)?;
    }
    store.rename_session(&session.id, plan.title.trim())?;
    Ok(session)
}

/// Le premier message de la session. Les citations donnent la parole à chacun, dans l'ordre (`rounds.rs`).
fn request(settings: &Settings, plan: &Plan) -> String {
    let task = plan.task.trim();
    if plan.reviewers.is_empty() {
        return task.into();
    }
    let cite = |bot: &String| format!("@{}", settings.bot_name(bot));
    let reviewers: Vec<String> = plan.reviewers.iter().map(cite).collect();
    let verb = if reviewers.len() > 1 { "relisent" } else { "relit" };
    format!("{} écrit, puis {} {verb}.\n\n{task}", cite(&plan.lead), reviewers.join(", "))
}

// ---------- les nouvelles ----------

/// Plus personne ne parle dans cette session. Dans un salon, les nouvelles qui attendaient entrent dans
/// le fil ; dans une session qu'il a lancée, c'est le moment d'en donner.
pub fn settled(state: &Arc<AppState>, session_id: &str, outcome: Outcome) {
    if !state.interactive {
        return;
    }
    let (state, id) = (state.clone(), session_id.to_string());
    if state.store.session(&id).is_ok_and(|s| s.room) {
        match deliver(&state, &id) {
            Ok(told) if outcome != Outcome::Stopped => {
                overseer::heard(&state, &id, &told);
                overseer::take_turn(&state, &id);
            }
            // L'utilisateur vient de faire taire le salon : le superviseur ne reprend pas la parole.
            Ok(_) => state.session(&id, |s| s.overseer_called = false),
            Err(e) => undelivered(&state, &id, e),
        }
    } else if let Ok(Some(proposal)) = state.store.proposal_of(&id) {
        tauri::async_runtime::spawn(async move {
            if let Err(e) = report(&state, &id, &proposal, outcome).await {
                undelivered(&state, &proposal.room, e);
            }
        });
    }
}

fn undelivered(state: &Arc<AppState>, room: &str, e: anyhow::Error) {
    tell(state, room, AgentEvent::Notice { message: format!("Nouvelles d'une session non enregistrées : {e:#}") });
}

/// Note comment la session a fini. Le salon n'en reçoit des nouvelles que si cela change, ou si son
/// superviseur l'avait renvoyée au travail : l'utilisateur peut y continuer seul sans que chaque tour se
/// répète ici.
async fn report(state: &Arc<AppState>, session_id: &str, proposal: &Proposal, outcome: Outcome) -> Result<()> {
    let store = &state.store;
    let files = match store.session(session_id)?.worktree {
        Some(_) => {
            let (root, base) = state.compared(session_id)?;
            let changes = tauri::async_runtime::spawn_blocking(move || worktree::changes(&root, &base)).await?;
            changes.ok().map(|c| c.files.len() as u32)
        }
        None => None,
    };
    let asked_by_user = last_request(state, session_id)?.is_none_or(|m| m.origin.is_none());
    let news = match proposal.outcome == Some(outcome) && asked_by_user {
        true => None,
        false => Some(news(&store.settings()?, proposal, outcome, files, &last_answers(state, session_id)?)),
    };
    store.end_proposal(&proposal.id, outcome, files, news.as_deref())?;
    announce(state, &proposal.id)?;
    let told = deliver(state, &proposal.room)?;
    overseer::heard(state, &proposal.room, &told);
    Ok(())
}

/// Le dernier message que la session a reçu, de l'utilisateur ou du superviseur.
fn last_request(state: &AppState, session_id: &str) -> Result<Option<Message>> {
    Ok(state.store.all_messages(session_id)?.into_iter().map(|m| m.message).rfind(Message::is_from_user))
}

/// La dernière réponse de chaque bot depuis le dernier message de l'utilisateur, dans l'ordre.
fn last_answers(state: &AppState, session_id: &str) -> Result<Vec<(String, String)>> {
    let mut answers: Vec<(String, String)> = Vec::new();
    for m in state.store.all_messages(session_id)?.into_iter().filter(|m| m.parent.is_none()).map(|m| m.message) {
        if m.is_from_user() {
            answers.clear();
        } else if m.role == "assistant" && !m.content.trim().is_empty() {
            let bot = m.bot.unwrap_or_default();
            answers.retain(|(by, _)| *by != bot);
            answers.push((bot, m.content.trim().to_string()));
        }
    }
    Ok(answers)
}

/// Le titre, comment la session a fini, puis ce que chacun a répondu. L'interface n'en montre que les deux
/// premières lignes, et reconnaît une session allée au bout à « Terminée » (`readReport`, `blocks.ts`).
fn news(settings: &Settings, proposal: &Proposal, outcome: Outcome, files: Option<u32>, answers: &[(String, String)]) -> String {
    let spoke = |bot: &String| answers.iter().any(|(by, _)| by == bot);
    let lead = settings.bot_name(&proposal.plan.lead);
    let mut ending = match outcome {
        Outcome::Done => format!("Terminée par {lead}"),
        Outcome::Failed => "Arrêtée sur une erreur".into(),
        Outcome::Stopped => "Interrompue".into(),
    };
    let reviewers: Vec<String> = proposal.plan.reviewers.iter().filter(|b| spoke(b)).cloned().collect();
    if outcome == Outcome::Done && !reviewers.is_empty() {
        ending.push_str(&format!(", relue par {}", names(settings, &reviewers)));
    }
    match files {
        Some(0) => ending.push_str(" · aucun fichier modifié"),
        Some(1) => ending.push_str(" · 1 fichier modifié"),
        Some(n) => ending.push_str(&format!(" · {n} fichiers modifiés")),
        None => {}
    }
    let said = answers.iter().map(|(bot, text)| format!("\n\n{} : {}", settings.bot_name(bot), clip(text, ANSWER_CHARS)));
    format!("{}\n{ending}{}", proposal.plan.title.trim(), said.collect::<String>())
}

/// Met dans le fil du salon les nouvelles qui attendaient, si personne n'y parle ni ne va le faire :
/// rien ne se glisse entre un appel d'outil et son résultat. Sinon, la fin du tour y reviendra. Renvoie les
/// propositions dont il a été question.
fn deliver(state: &Arc<AppState>, room: &str) -> Result<Vec<String>> {
    state.recorded(|| {
        let told = state.session(room, |s| -> Result<Vec<(String, String)>> {
            if s.is_busy() {
                return Ok(vec![]);
            }
            let waiting = state.store.waiting_reports(room)?;
            for (proposal, text) in &waiting {
                state.store.record_report(room, proposal, text)?;
            }
            Ok(waiting)
        })?;
        Ok(told
            .into_iter()
            .map(|(proposal, text)| {
                tell(state, room, AgentEvent::Report { proposal: proposal.clone(), text });
                proposal
            })
            .collect())
    })
}
