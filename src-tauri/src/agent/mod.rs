//! La boucle d'agent : appel au modèle, exécution des outils, sous-agents, permissions.

use crate::orchestrator::PlanPolicy;
use crate::rounds::{self, Cue};
use crate::state::{AppState, Decision, Verdict};
use crate::tools::{self, Access};
use crate::types::*;
use crate::{compact, llm};
use anyhow::{Result, anyhow, bail};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

mod context;
mod dispatch;
mod prompt;
mod step_loop;
#[cfg(test)]
mod tests;

pub use context::estimate_usage;
pub(crate) use context::run_compact;
pub use context::run_continue;
use context::*;
use dispatch::*;
pub(crate) use dispatch::{acts_alone, always_allowed, ask_permission_for, permission_mode};
pub(crate) use dispatch::{run_tool, sub_slots};
use prompt::*;
pub use prompt::{Instructions, ensure_global_instructions_file, ensure_instructions_file, instructions_file, instructions_state};
pub(crate) use step_loop::{LoopEnd, agent_loop, request_of_turn};

pub(crate) const MAIN_MAX_STEPS: usize = 60;
const SUB_MAX_STEPS: usize = 30;

#[derive(Clone)]
pub struct Ctx {
    /// Envoie un événement aux clients (injecté pour pouvoir tester sans fenêtre).
    pub emitter: Arc<dyn Fn(EventEnvelope) + Send + Sync>,
    pub state: Arc<AppState>,
    pub session_id: String,
    /// Le bot dont c'est le tour.
    pub bot: String,
    /// Il a le clavier : lui seul modifie les fichiers et lance des commandes. Les autres lisent.
    pub writes: bool,
    pub root: PathBuf,
    /// Réglages du tour : le rôle principal y est le modèle du bot (voir `Settings::for_bot`).
    pub settings: Settings,
    pub cancel: CancellationToken,
}

impl Ctx {
    pub(crate) fn emit(&self, parent: Option<&str>, event: AgentEvent) {
        (self.emitter)(EventEnvelope {
            session_id: self.session_id.clone(),
            parent: parent.map(String::from),
            bot: Some(self.bot.clone()),
            event,
        });
    }

    /// Le tour a lieu dans le salon du projet (voir `room.rs`).
    pub(crate) fn in_room(&self) -> bool {
        self.state.store.session(&self.session_id).is_ok_and(|s| s.room)
    }

    /// Compte les tokens d'un appel au modèle, et annonce le total de la session.
    pub(crate) fn spend(&self, ep: &Endpoint, stats: &Stats) {
        let store = &self.state.store;
        if let Ok(true) = store.spend(&self.session_id, &self.bot, ep, stats)
            && let Ok(spent) = store.spent(&self.session_id)
        {
            self.emit(None, AgentEvent::Spent { spent });
        }
    }

    /// Enregistre un message, signé du bot s'il ne vient pas de l'utilisateur, et l'annonce (voir
    /// `AppState::recorded`). Renvoie son id.
    pub(crate) fn record(&self, parent: Option<&str>, message: &Message, event: AgentEvent) -> Result<i64> {
        let bot = (message.role != "user").then(|| self.bot.clone());
        let message = Message { bot, ..message.clone() };
        self.state.recorded(|| {
            let id = self.state.store.add_message(&self.session_id, parent, &message)?;
            self.emit(parent, event);
            Ok(id)
        })
    }
}

/// Un tour tel que l'interface le voit : début, travail, erreur éventuelle (« Interrompu. » si
/// l'utilisateur a arrêté), puis fin. La session est libérée pour le tour suivant.
pub(crate) async fn in_turn(ctx: &Ctx, work: impl Future<Output = Result<()>>) {
    let started = std::time::Instant::now();
    ctx.state.session(&ctx.session_id, |s| s.waited_ms = 0);
    ctx.emit(None, AgentEvent::TurnStart);
    let outcome = match work.await {
        Ok(()) => Outcome::Done,
        Err(_) if ctx.cancel.is_cancelled() => {
            ctx.emit(None, AgentEvent::Error { message: "Interrompu.".into() });
            Outcome::Stopped
        }
        Err(e) => {
            ctx.emit(None, AgentEvent::Error { message: format!("{e:#}") });
            Outcome::Failed
        }
    };
    // Libéré en même temps que les files sont relevées : un message arrivé après lance un tour.
    let (queued, leftover, waited, call) = ctx.state.session(&ctx.session_id, |s| {
        s.running = None;
        // Un tour arrêté ou échoué coupe la parole aux bots qui attendaient.
        if outcome != Outcome::Done {
            s.round.queue.clear();
        }
        let (queued, leftover) = (s.queued.take(), std::mem::take(&mut s.steer));
        // Un message passe devant eux : ils parleront à la fin de son tour. Le suivant reste dans la file
        // jusqu'à ce que son tour commence (`runner::begin`) : un message arrivé d'ici là le voit encore.
        let call = if queued.is_none() && leftover.is_empty() { s.round.queue.front().cloned() } else { None };
        (queued, leftover, std::mem::take(&mut s.waited_ms), call)
    });
    // Enregistré avant la fin du tour : l'interface relit les sessions à ce moment-là.
    let worked = (started.elapsed().as_millis() as u64).saturating_sub(waited) as i64;
    if let Err(e) = ctx.state.store.add_work(&ctx.session_id, worked) {
        ctx.emit(None, AgentEvent::Notice { message: format!("Temps de travail non enregistré : {e:#}") });
    }
    let next = queued.is_some() || !leftover.is_empty() || call.is_some();
    ctx.emit(None, AgentEvent::TurnEnd { outcome, next });
    if !next {
        crate::room::settled(&ctx.state, &ctx.session_id, outcome);
    }
    // Le message de l'utilisateur d'abord : ceux du superviseur se glissent dans son tour.
    crate::runner::send_queued(&ctx.state, &ctx.session_id, queued);
    crate::runner::follow_up(&ctx.state, &ctx.session_id, leftover);
    crate::runner::next_bot(&ctx.state, &ctx.session_id, call);
}

/// Un tour où un bot répond : les clients savent qui parlera ensuite, et sa réponse peut en citer
/// d'autres (voir `rounds.rs`).
pub(crate) async fn in_reply(ctx: &Ctx, work: impl Future<Output = Result<()>>) {
    in_turn(ctx, async {
        rounds::show(ctx);
        work.await?;
        rounds::pass_on(ctx);
        Ok(())
    })
    .await
}

/// Avant un tour : reprend le contexte et les slots que les serveurs annoncent, et les
/// enregistre s'ils ont changé (la jauge de contexte lit les réglages). Renvoie aussi true dans
/// ce cas. À appeler là où un tour est lancé pour l'utilisateur, pas dans `run_turn` : les
/// tests comptent les requêtes.
pub async fn with_live_servers(mut ctx: Ctx) -> (Ctx, bool) {
    let changed = llm::sync_servers(&ctx.state.http, &mut ctx.settings).await;
    if changed {
        // Les réglages ont pu être modifiés depuis le début du tour : on n'y reporte que ce qui a été lu.
        let saved = ctx.state.store.settings().and_then(|mut s| {
            s.take_detected(&ctx.settings, &ctx.bot);
            ctx.state.store.save_settings(&s)
        });
        if let Err(e) = saved {
            ctx.emit(None, AgentEvent::Notice { message: format!("Réglages du serveur non enregistrés : {e:#}") });
        }
    }
    (ctx, changed)
}

#[cfg(test)]
pub async fn run_turn(ctx: Ctx, text: String, attachments: Vec<String>) {
    run_turn_as(ctx, Draft { text, attachments, sent_id: None }.into()).await
}

/// Un tour d'un bot à modèle, ouvert par un message ou parce que c'est à lui de parler.
pub async fn run_turn_as(ctx: Ctx, cue: Cue) {
    in_reply(&ctx, turn(&ctx, cue)).await
}

/// Enregistre le message qui ouvre un tour (ou le recadre), puis l'annonce à tous les clients.
/// `sent_id` : voir `Draft`. Renvoie son id.
pub(crate) fn say(ctx: &Ctx, message: &Message, sent_id: Option<String>) -> Result<i64> {
    let event = AgentEvent::UserMessage {
        text: message.content.clone(),
        attachments: message.attachments.clone(),
        images: message.images.clone(),
        origin: message.origin.clone(),
        sent_id,
    };
    ctx.record(None, message, event)
}

/// « /init » ou « /init … » : la commande qui fait écrire le fichier d'instructions du projet.
fn is_init(text: &str) -> bool {
    text.split_whitespace().next() == Some("/init")
}

/// Consigne jointe à un message « /init » (envoyée au modèle, pas affichée), comme pour un skill.
fn init_context(root: &std::path::Path) -> String {
    let name = instructions_file(root).unwrap_or(prompt::INSTRUCTIONS_NAMES[0]);
    format!(
        "[Willy] The user's message below starts with /init: they ask you to write or update {name}, the project \
         instructions file at the root of the project folder. Willy sends this file to the model with every turn, so \
         that a new session does not have to rediscover the project. What follows /init in their message, if \
         anything, says what to focus on.\n\n\
         1. Explore first: the README, the manifests (package.json, Cargo.toml, pyproject.toml, Makefile…), the \
         folder layout, the test and CI configuration. If {name} already exists, read it.\n\
         2. Then write {name} with only what cannot be guessed at a glance: what the project is (2 or 3 sentences), \
         where the main parts live, the exact commands to install, run, test and lint, the conventions actually \
         followed in the code, and the pitfalls.\n\
         3. If the file already exists, keep what the user wrote: add what is missing and fix what is wrong, do not \
         rewrite it from scratch.\n\n\
         Keep it under {max} characters: anything longer is cut before it reaches the model. Write it in the language \
         of the README. Do not invent: leave out what you could not check in the files. Finish with a short summary \
         of what you wrote.",
        max = prompt::INSTRUCTIONS_MAX * 2 / 3
    )
}

/// Ajouté aux pièces jointes d'un message envoyé sans texte.
const FILES_ONLY_NOTE: &str = "\n\nThe user sent these files without a message. Say briefly what they are, \
    then ask what to do with them: do not start a task on your own.";

/// Les images jointes par l'utilisateur sont gardées avec celles de la session, comme les images
/// des outils : le fil les montre, et un modèle qui les lit les reçoit avec le message. Une image
/// illisible ou trop lourde reste une simple mention dans le texte.
fn attach_images(ctx: &Ctx, user: &mut Message) {
    let pictures: Vec<crate::images::Picture> = user
        .attachments
        .iter()
        .map(|a| tools::resolve(&ctx.root, a))
        .filter(|path| path.is_file())
        .filter_map(|path| crate::images::Picture::from_file(&path).ok())
        .take(crate::images::MAX_PER_RESULT)
        .collect();
    user.images = crate::images::keep(&ctx.state.data_dir, &ctx.session_id, &pictures);
    if !user.images.is_empty() && ctx.settings.sees_images(RoleName::Main) {
        let max = crate::images::max_side(&ctx.settings.image_detail);
        user.look = Some(true);
        user.image_tokens = crate::images::cost(&ctx.state.data_dir, &ctx.session_id, &user.images, max);
    }
}

async fn turn(ctx: &Ctx, cue: Cue) -> Result<()> {
    let (Draft { text, attachments, sent_id }, origin) = match cue {
        Cue::Message { draft, origin } => (draft, origin),
        Cue::Turn { by } => {
            let mut history = own_history(ctx)?;
            // D'ordinaire, ce que les autres viennent de dire se termine déjà par ces mots (`relay::view`).
            match history.last_mut().filter(|m| m.role == "user") {
                None => history.push(Message::user(rounds::opens(ctx, &by))),
                Some(last) if by == rounds::By::News => last.content.push_str(&format!("\n\n{}", rounds::opens(ctx, &by))),
                Some(_) => {}
            }
            return answer(ctx, &mut history, "").await;
        }
    };
    let user = user_message(ctx, text.clone(), attachments, origin).await?;
    say(ctx, &user, sent_id)?;
    if user.origin.is_none() {
        rounds::tell_absent(ctx, &text);
    }
    title_session(ctx, &user)?;
    answer(ctx, &mut own_history(ctx)?, &text).await
}

/// Le message de l'utilisateur tel que le modèle le reçoit : ses pièces jointes, les skills et
/// connecteurs qu'il cite, ses images. Sert au message qui ouvre un tour comme à celui qui attendait
/// et que le tour en cours lit à son étape suivante.
pub(super) async fn user_message(ctx: &Ctx, text: String, attachments: Vec<String>, origin: Option<String>) -> Result<Message> {
    // L'Assistant n'a ni skills ni /init : ce sont des outils de projet.
    let assistant = ctx.state.store.is_assistant(&ctx.session_id);
    let mut context = tools::attachment_context(&ctx.root, &attachments).await;
    // Des fichiers sans un mot : le modèle sait qu'il n'y a pas de demande à deviner.
    if text.trim().is_empty()
        && let Some(c) = &mut context
    {
        c.push_str(FILES_ONLY_NOTE);
    }
    // Ce que l'utilisateur cite, en tête du message ou au milieu d'une phrase : les instructions des
    // skills (« /nom ») et la consigne des connecteurs MCP (« @nom ») partent avec le message, et y
    // restent. /init aussi, en tête ; un skill du projet nommé « init » passe avant la commande de Willy.
    let mut loaded = Vec::new();
    if origin.is_none() && !assistant {
        let root = own_project_root(ctx);
        let skills = if text.contains('/') { crate::skills::list(&root) } else { Vec::new() };
        let invoked = crate::skills::invoked(&skills, &text);
        if is_init(&text) && !invoked.iter().any(|s| s.name == "init") {
            loaded.push(init_context(&ctx.root));
        }
        if !invoked.is_empty() {
            loaded.push(crate::skills::invocation_context(&invoked)?);
        }
        loaded.extend(crate::mentions::mcp_context(&own_mcp_home(ctx), &text));
    }
    if !loaded.is_empty() {
        let loaded = loaded.join("\n\n");
        context = Some(match context {
            Some(c) => format!("{c}\n\n{loaded}"),
            None => loaded,
        });
    }
    for a in &attachments {
        remember_file(ctx, &tools::resolve(&ctx.root, a));
    }
    let mut user = Message { role: "user".into(), content: text, attachments, context, origin, ..Default::default() };
    attach_images(ctx, &mut user);
    Ok(user)
}

/// Répond au dernier message de `history`, auquel Willy joint ce que le bot doit savoir de ce tour
/// (ni enregistré ni affiché). `goal` : la demande de l'utilisateur, pour un plan éventuel.
async fn answer(ctx: &Ctx, history: &mut Vec<Message>, goal: &str) -> Result<()> {
    if let Some(last) = history.last_mut() {
        if permission_mode(ctx) == "yolo" && ctx.writes && !ctx.state.store.is_assistant(&ctx.session_id) {
            last.content.push_str(AUTONOMOUS_NOTE);
        }
        if let Some(note) = rounds::exhausted(ctx) {
            last.content.push_str(&format!("\n\n{note}"));
        }
    }
    main_turn(ctx, history, goal).await
}

/// Le tour de l'agent principal, puis le plan qu'il a éventuellement confié à l'orchestrateur.
async fn main_turn(ctx: &Ctx, history: &mut Vec<Message>, goal: &str) -> Result<()> {
    // L'Assistant a ses propres outils, qui agissent dans sa machine ; ni plan, ni sous-agents.
    if ctx.state.store.is_assistant(&ctx.session_id) {
        let specs = prompt::assistant_specs(&ctx.state, &ctx.session_id);
        agent_loop(ctx, None, history, &specs, &main_endpoint(ctx), MAIN_MAX_STEPS, PlanPolicy::Auto).await?;
        return Ok(());
    }
    load_extensions(ctx).await;
    // Sans clavier : de quoi lire et conseiller, pas de plan à exécuter.
    if !ctx.writes {
        agent_loop(ctx, None, history, &reader_specs(ctx), &main_endpoint(ctx), MAIN_MAX_STEPS, PlanPolicy::Keep).await?;
        return Ok(());
    }
    let specs = with_extensions(ctx, tools::specs(true), false);
    let end = agent_loop(ctx, None, history, &specs, &main_endpoint(ctx), MAIN_MAX_STEPS, PlanPolicy::Auto).await?;
    crate::orchestrator::after_turn(ctx, history, goal, PlanPolicy::Auto, end).await
}

/// Consigne ajoutée (sans être enregistrée) au message d'un tour autonome : mode Yolo ou `willy run`.
const AUTONOMOUS_NOTE: &str = "\n\n[Willy] Autonomous mode: nobody is watching and nobody can answer questions. \
    Make reasonable choices and state them. For a task with several steps, write a plan with todo_write: Willy runs \
    each step with a sub-agent. Check your work (tests, build) and fix what fails. When you are done, end with a \
    summary: what you did, the files you created or changed, what you checked and the result, and what is left \
    or failed. Be factual.";

/// Tour lancé par `willy run` : le texte du fichier d'instructions, puis le plan éventuel.
/// Renvoie la dernière réponse de l'agent (son résumé).
pub async fn run_script(ctx: &Ctx, text: String) -> Result<String> {
    let user = Message::user(text.clone());
    ctx.state.store.add_message(&ctx.session_id, None, &user)?;
    let mut history = ctx.state.store.history(&ctx.session_id)?;
    if let Some(last) = history.last_mut() {
        last.content.push_str(AUTONOMOUS_NOTE);
    }
    main_turn(ctx, &mut history, &text).await?;
    Ok(history
        .iter()
        .rev()
        .find(|m| m.role == "assistant" && !m.content.trim().is_empty())
        .map(|m| m.content.trim().to_string())
        .unwrap_or_default())
}

/// Fichiers créés ou modifiés pendant la session (agent principal et sous-agents).
pub fn files_changed(ctx: &Ctx) -> Vec<String> {
    tracked_facts(ctx).files_changed
}

/// Dossier du projet de la session (les serveurs MCP y tournent et ses skills y sont lus, même
/// pour un worktree).
fn project_root(state: &AppState, session_id: &str) -> Option<PathBuf> {
    let session = state.store.session(session_id).ok()?;
    state.store.project(&session.project_id).ok().map(|p| PathBuf::from(p.path))
}

fn own_project_root(ctx: &Ctx) -> PathBuf {
    project_root(&ctx.state, &ctx.session_id).unwrap_or_else(|| ctx.root.clone())
}

/// Le même dossier, avec ce que l'utilisateur a répondu pour les connecteurs du projet.
fn own_mcp_home(ctx: &Ctx) -> crate::mcp::Home {
    let store = &ctx.state.store;
    let trust = store.session(&ctx.session_id).and_then(|s| store.connector_trust(&s.project_id)).unwrap_or_default();
    crate::mcp::Home { root: own_project_root(ctx), trust }
}

/// Au début d'un tour : lance les serveurs MCP du projet et lit ses skills, et retient les deux
/// pour la session. La boucle d'agent et les sous-agents s'en servent sans relire le disque.
async fn load_extensions(ctx: &Ctx) {
    let home = own_mcp_home(ctx);
    let skills = crate::skills::list(&home.root);
    ctx.state.session(&ctx.session_id, |s| s.skills = skills);
    let waiting = home.unanswered();
    // Dite une fois par session : la question, elle, reste au-dessus de la zone de saisie.
    if !waiting.is_empty() && ctx.state.session(&ctx.session_id, |s| s.mcp_warned.insert(waiting.join(", "))) {
        let message =
            format!("Connecteurs du projet pas lancés, ils attendent ton accord (Réglages → Connecteurs) : {}", waiting.join(", "));
        ctx.emit(None, AgentEvent::Notice { message });
    }
    let (tools, errors) = tokio::select! {
        started = ctx.state.mcp.tools_for(&home) => started,
        // Le tour s'arrête à l'appel suivant au modèle.
        _ = ctx.cancel.cancelled() => return,
    };
    for e in errors {
        if ctx.state.session(&ctx.session_id, |s| s.mcp_warned.insert(e.to_string())) {
            ctx.emit(None, AgentEvent::Notice { message: format!("Serveur MCP indisponible : {e}") });
        }
    }
    ctx.state.session(&ctx.session_id, |s| s.mcp_tools = tools);
}

fn skills(ctx: &Ctx) -> Vec<crate::skills::Skill> {
    ctx.state.session(&ctx.session_id, |s| s.skills.clone())
}

fn mcp_tools(state: &AppState, session_id: &str) -> Vec<crate::mcp::McpTool> {
    state.session(session_id, |s| s.mcp_tools.clone())
}

/// Ajoute ce qui dépend du poste et du projet : les serveurs, le canevas de design, le navigateur intégré s'il y a un
/// navigateur à piloter, l'outil `skill` s'il y a des skills, et les outils MCP (ou `tool_search`
/// s'ils sont nombreux) ; en lecture seule, ni serveurs, ni canevas, ni navigateur, et seulement les outils MCP
/// sans effet.
pub(crate) fn with_extensions(ctx: &Ctx, specs: Vec<Value>, read_only: bool) -> Vec<Value> {
    extended(specs, &skills(ctx), harmless(mcp_tools(&ctx.state, &ctx.session_id), read_only), read_only)
}

/// Outils MCP de qui ne doit rien changer (un bot sans clavier, `/plan`) : ceux qui se disent sans
/// effet. Les autres les ont tous.
fn harmless(tools: Vec<crate::mcp::McpTool>, read_only: bool) -> Vec<crate::mcp::McpTool> {
    tools.into_iter().filter(|t| !read_only || t.read_only).collect()
}

fn extended(mut specs: Vec<Value>, skills: &[crate::skills::Skill], mcp: Vec<crate::mcp::McpTool>, read_only: bool) -> Vec<Value> {
    if !read_only {
        specs.extend(crate::servers::specs());
        specs.extend(crate::canvas::specs(crate::browser::available()));
    }
    if !read_only && crate::browser::available() {
        specs.extend(crate::browser::specs());
    }
    specs.extend(crate::skills::spec(skills));
    specs.extend(crate::mcp::specs_for(&mcp));
    specs
}

/// Les outils d'un bot sans clavier : ceux qui ne font que lire, et dans un salon de quoi proposer ou
/// suivre des sessions.
fn reader_specs(ctx: &Ctx) -> Vec<Value> {
    let mut specs = with_extensions(ctx, tools::read_only_specs(), true);
    if let Some(room) = ctx.state.store.session(&ctx.session_id).ok().filter(|s| s.room) {
        specs.extend(crate::room::specs(&room, &ctx.bot));
    }
    specs
}

/// `/plan` : le modèle explore, écrit un plan, puis l'orchestrateur l'exécute.
pub async fn run_plan(ctx: Ctx, message: Draft) {
    in_reply(&ctx, plan(&ctx, message)).await
}

async fn plan(ctx: &Ctx, message: Draft) -> Result<()> {
    let text = message.text;
    if ctx.state.store.is_assistant(&ctx.session_id) {
        bail!("/plan sert aux sessions de code, pas à l'Assistant");
    }
    if main_endpoint(ctx).chat_only {
        bail!("ce modèle ne sait pas appeler d'outils : il ne peut ni écrire de plan, ni lire les fichiers");
    }
    let user = Message::user(text.clone());
    say(ctx, &user, message.sent_id)?;
    title_session(ctx, &user)?;
    let mut history = own_history(ctx)?;
    // La consigne de planification n'est pas enregistrée : seul le message de l'utilisateur l'est.
    if let Some(last) = history.last_mut() {
        last.content.push_str(
            "\n\n[Willy] Plan this task before doing it. Look at the files you need, then call todo_write \
             with 3 to 8 concrete steps, each one a self-contained piece of work. Mark with independent=true \
             the steps that do not depend on the previous one. Do not do the steps yourself: Willy runs them.",
        );
    }
    load_extensions(ctx).await;
    let mut specs = tools::read_only_specs();
    specs.extend(tools::specs(true).into_iter().filter(|s| s["function"]["name"] == "todo_write"));
    let specs = with_extensions(ctx, specs, true);
    let end = agent_loop(ctx, None, &mut history, &specs, &main_endpoint(ctx), 15, PlanPolicy::Always).await?;
    if end.handoff.is_none() {
        bail!("le modèle n'a pas écrit de plan (todo_write)");
    }
    crate::orchestrator::after_turn(ctx, &mut history, &text, PlanPolicy::Always, end).await
}

/// Le modèle principal, épinglé sur le slot 0 si l'utilisateur l'a demandé.
pub(crate) fn main_endpoint(ctx: &Ctx) -> Endpoint {
    let mut ep = ctx.settings.endpoint(RoleName::Main);
    if ctx.settings.pin_slots && ep.slots > 1 {
        ep.slot = Some(0);
    }
    ep
}

/// Titre d'une session sans titre, d'après son premier message ; s'il a du texte, le modèle de
/// titre le reformule ensuite.
fn title_session(ctx: &Ctx, user: &Message) -> Result<()> {
    let untitled = ctx.state.store.maybe_set_title(&ctx.session_id, &user.content, &user.attachments)?;
    if untitled && !user.content.trim().is_empty() && !ctx.settings.endpoint(RoleName::Title).model.is_empty() {
        tokio::spawn(name_session(ctx.clone(), user.content.clone()));
    }
    Ok(())
}

/// Titre court de la session, proposé par le modèle des titres.
async fn name_session(ctx: Ctx, first_message: String) {
    let ep = ctx.settings.endpoint(RoleName::Title);
    let request = [
        Message::system(
            "Write a short title (3 to 6 words) for a conversation that starts with the user message below. \
             Use the language of the message. Reply with the title only: no quotes, no final period."
                .into(),
        ),
        Message::user(tools::clip(&first_message, 2000)),
    ];
    let Ok(c) = llm::complete(&ctx.state.http, &ep, &request, &[], &ctx.cancel, |_| {}).await else { return };
    ctx.spend(&ep, &c.stats);
    let title: String = c
        .content
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .trim_matches(|ch: char| matches!(ch, '"' | '«' | '»' | '*' | '#' | '.') || ch.is_whitespace())
        .chars()
        .take(60)
        .collect();
    if !title.is_empty() && ctx.state.store.rename_session(&ctx.session_id, &title).is_ok() {
        ctx.emit(None, AgentEvent::Title { title });
    }
}
