//! La boucle d'agent : appel au modèle, exécution des outils, sous-agents, permissions.

use crate::state::AppState;
use crate::tools::{self, Access};
use crate::types::*;
use crate::{compact, llm};
use anyhow::{anyhow, bail, Result};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

pub(crate) const MAIN_MAX_STEPS: usize = 60;
const SUB_MAX_STEPS: usize = 30;

#[derive(Clone)]
pub struct Ctx {
    /// Envoie un événement à l'interface (injecté pour pouvoir tester sans fenêtre).
    pub emitter: Arc<dyn Fn(EventEnvelope) + Send + Sync>,
    pub state: Arc<AppState>,
    pub session_id: String,
    pub root: PathBuf,
    pub settings: Settings,
    pub cancel: CancellationToken,
}

impl Ctx {
    pub(crate) fn emit(&self, parent: Option<&str>, event: AgentEvent) {
        (self.emitter)(EventEnvelope { session_id: self.session_id.clone(), parent: parent.map(String::from), event });
    }
}

pub async fn run_turn(ctx: Ctx, text: String, attachments: Vec<String>) {
    ctx.emit(None, AgentEvent::TurnStart);
    if let Err(e) = turn(&ctx, text, attachments).await {
        let message = if ctx.cancel.is_cancelled() { "Interrompu.".to_string() } else { format!("{e:#}") };
        ctx.emit(None, AgentEvent::Error { message });
    }
    ctx.state.running.lock().unwrap().remove(&ctx.session_id);
    ctx.emit(None, AgentEvent::TurnEnd);
}

async fn turn(ctx: &Ctx, text: String, attachments: Vec<String>) -> Result<()> {
    let context = tools::attachment_context(&ctx.root, &attachments).await;
    for a in &attachments {
        remember_file(ctx, &tools::resolve(&ctx.root, a));
    }
    let user = Message { role: "user".into(), content: text.clone(), attachments, context, ..Default::default() };
    ctx.state.store.add_message(&ctx.session_id, None, &user)?;
    if ctx.state.store.maybe_set_title(&ctx.session_id, &text)? && !ctx.settings.endpoint("title").model.is_empty() {
        tokio::spawn(name_session(ctx.clone(), text.clone()));
    }
    let mut history = ctx.state.store.history(&ctx.session_id)?;
    load_mcp(ctx).await;
    let specs = with_mcp(ctx, tools::specs(true), false);
    agent_loop(ctx, None, &mut history, &specs, &main_endpoint(ctx), MAIN_MAX_STEPS).await?;
    crate::orchestrator::after_turn(ctx, &mut history, &text).await
}

/// Dossier du projet de la session (les serveurs MCP y tournent, même pour un worktree).
fn project_root(ctx: &Ctx) -> PathBuf {
    ctx.state
        .store
        .session(&ctx.session_id)
        .and_then(|s| ctx.state.store.project(&s.project_id))
        .map(|p| PathBuf::from(p.path))
        .unwrap_or_else(|_| ctx.root.clone())
}

/// Lance les serveurs MCP du projet et retient leurs outils pour la session.
async fn load_mcp(ctx: &Ctx) {
    let (tools, errors) = ctx.state.mcp.tools_for(&project_root(ctx)).await;
    for e in errors {
        if ctx.state.mcp_warned.lock().unwrap().insert(format!("{}|{e}", ctx.session_id)) {
            ctx.emit(None, AgentEvent::Notice { message: format!("Serveur MCP indisponible : {e}") });
        }
    }
    ctx.state.mcp_tools.lock().unwrap().insert(ctx.session_id.clone(), tools);
}

fn mcp_tools(ctx: &Ctx) -> Vec<crate::mcp::McpTool> {
    ctx.state.mcp_tools.lock().unwrap().get(&ctx.session_id).cloned().unwrap_or_default()
}

/// Ajoute les outils MCP (ou `tool_search` s'ils sont nombreux) ; en lecture seule, seulement
/// ceux qui se déclarent sans effet.
pub(crate) fn with_mcp(ctx: &Ctx, mut specs: Vec<Value>, read_only: bool) -> Vec<Value> {
    let tools: Vec<_> = mcp_tools(ctx).into_iter().filter(|t| !read_only || t.read_only).collect();
    specs.extend(crate::mcp::specs_for(&tools));
    specs
}

/// `/plan` : le modèle explore, écrit un plan, puis l'orchestrateur l'exécute.
pub async fn run_plan(ctx: Ctx, text: String) {
    ctx.emit(None, AgentEvent::TurnStart);
    ctx.state.plan_requested.lock().unwrap().insert(ctx.session_id.clone());
    let result = async {
        let user = Message::user(text.clone());
        ctx.state.store.add_message(&ctx.session_id, None, &user)?;
        if ctx.state.store.maybe_set_title(&ctx.session_id, &text)? && !ctx.settings.endpoint("title").model.is_empty() {
            tokio::spawn(name_session(ctx.clone(), text.clone()));
        }
        let mut history = ctx.state.store.history(&ctx.session_id)?;
        // La consigne de planification n'est pas enregistrée : seul le message de l'utilisateur l'est.
        if let Some(last) = history.last_mut() {
            last.content.push_str(
                "\n\n[Willy] Plan this task before doing it. Look at the files you need, then call todo_write \
                 with 3 to 8 concrete steps, each one a self-contained piece of work. Mark with independent=true \
                 the steps that do not depend on the previous one. Do not do the steps yourself: Willy runs them.",
            );
        }
        load_mcp(&ctx).await;
        let mut specs = tools::read_only_specs();
        specs.extend(tools::specs(true).into_iter().filter(|s| s["function"]["name"] == "todo_write"));
        let specs = with_mcp(&ctx, specs, true);
        agent_loop(&ctx, None, &mut history, &specs, &main_endpoint(&ctx), 15).await?;
        if !ctx.state.handoff.lock().unwrap().contains_key(&ctx.session_id) {
            bail!("le modèle n'a pas écrit de plan (todo_write)");
        }
        crate::orchestrator::after_turn(&ctx, &mut history, &text).await
    }
    .await;
    ctx.state.plan_requested.lock().unwrap().remove(&ctx.session_id);
    if let Err(e) = result {
        let message = if ctx.cancel.is_cancelled() { "Interrompu.".to_string() } else { format!("{e:#}") };
        ctx.emit(None, AgentEvent::Error { message });
    }
    ctx.state.running.lock().unwrap().remove(&ctx.session_id);
    ctx.emit(None, AgentEvent::TurnEnd);
}

/// Le modèle principal, épinglé sur le slot 0 si l'utilisateur l'a demandé.
pub(crate) fn main_endpoint(ctx: &Ctx) -> Endpoint {
    let mut ep = ctx.settings.endpoint("main");
    if ctx.settings.pin_slots && ep.slots > 1 {
        ep.slot = Some(0);
    }
    ep
}

/// Titre court de la session, proposé par le modèle des titres.
async fn name_session(ctx: Ctx, first_message: String) {
    let ep = ctx.settings.endpoint("title");
    let request = [
        Message::system(
            "Write a short title (3 to 6 words) for a conversation that starts with the user message below. \
             Use the language of the message. Reply with the title only: no quotes, no final period."
                .into(),
        ),
        Message::user(tools::clip(&first_message, 2000)),
    ];
    let Ok(c) = llm::complete(&ctx.state.http, &ep, &request, &[], &ctx.cancel, |_| {}).await else { return };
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

fn system_prompt(ctx: &Ctx, sub_agent: bool) -> String {
    system_text(&ctx.root, &ctx.settings, sub_agent)
}

/// Fichier d'instructions du projet lu par Willy, s'il y en a un.
pub fn instructions_file(root: &std::path::Path) -> Option<&'static str> {
    ["WILLY.md", "AGENTS.md", "CLAUDE.md"].into_iter().find(|n| root.join(n).is_file())
}

fn system_text(root_path: &std::path::Path, settings: &Settings, sub_agent: bool) -> String {
    let date = chrono::Local::now().format("%Y-%m-%d");
    let root = root_path.display();
    let mut p = if sub_agent {
        format!(
            "You are a sub-agent of Willy, a local coding and research assistant. \
             Project folder: {root}. Today: {date}. OS: {os}, shell for the bash tool: {shell}.\n\n\
             Complete the task you are given using the tools, then reply with a concise final report \
             containing everything the main agent needs (file paths, findings, what you changed). \
             You cannot ask questions: make reasonable choices and state them.\n",
            os = std::env::consts::OS,
            shell = tools::shell_name()
        )
    } else {
        format!(
            "You are Willy, a coding and research assistant running locally on the user's machine. \
             Project folder: {root}. Today: {date}. OS: {os}, shell for the bash tool: {shell}.\n\n\
             Guidelines:\n\
             - Use the tools to look at files instead of guessing. Read a file before editing it.\n\
             - Paths are relative to the project folder.\n\
             - For tasks with 3 or more steps, keep a short plan with todo_write and update it as you go.\n\
             - Use task to hand a self-contained search or sub-task to a sub-agent; it only returns its final report.{par}\n\
             - Be concise. Answer in the user's language.\n\
             - When you are done, give a short summary of what you did.\n",
            os = std::env::consts::OS,
            shell = tools::shell_name(),
            par = if settings.parallel_agents > 1 {
                format!(
                    " Up to {} sub-agents run at the same time: call task several times in one reply for independent sub-tasks.",
                    settings.parallel_agents
                )
            } else {
                String::new()
            }
        )
    };
    if let Some(name) = instructions_file(root_path) {
        if let Ok(t) = std::fs::read_to_string(root_path.join(name)) {
            p.push_str(&format!("\nProject instructions ({name}):\n{}\n", tools::clip(&t, 6000)));
        }
    }
    p
}

/// Répartit `total` tokens entre les catégories du prompt, au prorata des caractères.
fn context_usage(system: &str, specs: &[Value], history: &[Message], total: Option<u64>, window: u32) -> ContextUsage {
    let tools_chars = specs.iter().map(|s| s.to_string().len()).sum::<usize>();
    let summary_chars = history.iter().filter(|m| m.is_summary == Some(true)).map(|m| compact::chars(std::slice::from_ref(m))).sum::<usize>();
    let msg_chars = compact::chars(history).saturating_sub(summary_chars);
    let parts = [system.len(), tools_chars, msg_chars, summary_chars];
    let all: usize = parts.iter().sum::<usize>().max(1);
    let (total, estimated) = match total {
        Some(t) => (t, false),
        None => ((all as f64 / 3.5) as u64, true),
    };
    let share = |c: usize| (total as f64 * c as f64 / all as f64).round() as u64;
    ContextUsage {
        prompt_tokens: total,
        context_window: window,
        system: share(parts[0]),
        tools: share(parts[1]),
        messages: share(parts[2]),
        summary: share(parts[3]),
        threshold: compact::THRESHOLD,
        estimated,
    }
}

/// Estimation de l'occupation du contexte d'une session, avant tout appel au modèle.
pub fn estimate_usage(state: &AppState, session_id: &str, root: &std::path::Path, settings: &Settings) -> Result<ContextUsage> {
    let history = state.store.history(session_id)?;
    let ep = settings.endpoint("main");
    Ok(context_usage(&system_text(root, settings, false), &tools::specs(true), &history, None, ep.context_window))
}

/// Prépare l'historique pour le modèle et complète les appels d'outils restés sans réponse.
fn prepare_history(history: &[Message]) -> Vec<Message> {
    let answered: HashSet<&str> = history.iter().filter_map(|m| m.tool_call_id.as_deref()).collect();
    let mut out = Vec::with_capacity(history.len());
    for m in history {
        out.push(m.clone());
        for tc in &m.tool_calls {
            if !answered.contains(tc.id.as_str()) {
                out.push(Message::tool_result(&tc.id, &tc.name, "Interrompu par l'utilisateur.".into(), true));
            }
        }
    }
    out
}

/// Budget de contexte d'une boucle d'agent. Les estimations partent du nombre de caractères,
/// avec un ratio caractères/token recalé sur les vrais chiffres renvoyés par le serveur.
struct Budget {
    window: f64,
    /// Caractères par token, calibré.
    ratio: f64,
    /// Prompt système et définitions d'outils, envoyés à chaque appel.
    fixed_chars: usize,
    summaries: usize,
    last_summary_step: Option<usize>,
    summary_failed: bool,
    gave_up: bool,
}

impl Budget {
    fn new(window: u32, system: &str, specs: &[Value]) -> Self {
        let fixed_chars = system.len() + specs.iter().map(|s| s.to_string().len()).sum::<usize>();
        Budget {
            window: window as f64,
            ratio: 3.5,
            fixed_chars,
            summaries: 0,
            last_summary_step: None,
            summary_failed: false,
            gave_up: false,
        }
    }

    fn tokens(&self, history: &[Message]) -> f64 {
        (self.fixed_chars + compact::chars(history)) as f64 / self.ratio
    }

    fn over(&self, history: &[Message], share: f64) -> bool {
        self.tokens(history) > self.window * share
    }

    /// Nombre de caractères correspondant à une part de la fenêtre.
    fn chars_for(&self, share: f64) -> usize {
        (self.window * share * self.ratio) as usize
    }

    /// Recale le ratio sur le nombre de tokens réellement envoyés. Les valeurs aberrantes
    /// (Ollama ne compte parfois que la partie hors cache) sont ignorées.
    fn calibrate(&mut self, sent: &[Message], prompt_tokens: u64) {
        if prompt_tokens < 200 {
            return;
        }
        let r = (self.fixed_chars + compact::chars(sent)) as f64 / prompt_tokens as f64;
        if (1.5..=8.0).contains(&r) {
            self.ratio = r.clamp(2.5, 5.0);
        }
    }

    /// Taille maximale d'un résultat d'outil : ~8 % du contexte, ~5 % pour un rapport de sous-agent.
    fn tool_cap(&self, tool: &str) -> usize {
        if tool == "task" { self.chars_for(0.05).clamp(1500, 24_000) } else { self.chars_for(0.08).clamp(2000, 48_000) }
    }

    fn may_summarize(&self, step: usize) -> bool {
        !self.summary_failed
            && !self.gave_up
            && self.summaries < compact::MAX_PER_TURN
            && self.last_summary_step.is_none_or(|s| step >= s + compact::MIN_GAP)
    }
}

/// Garde l'historique dans la fenêtre, du moins coûteux au plus coûteux :
/// 1. raccourcir les vieux résultats d'outils (gratuit) ;
/// 2. résumer le début de l'historique (un appel au modèle, au plus 2 par tour, espacés) ;
/// 3. en dernier recours, retirer les plus vieux messages pour que la requête passe.
/// Rien ne se passe sous le seuil de 75 % : le début du prompt reste stable pour le cache.
async fn manage_context(
    ctx: &Ctx,
    parent: Option<&str>,
    history: &mut Vec<Message>,
    slot: Option<u32>,
    b: &mut Budget,
    step: usize,
) -> Result<()> {
    if !b.over(history, compact::THRESHOLD) {
        return Ok(());
    }
    for share in [0.03, 0.01] {
        compact::shrink_old_tool_results(history, 6, b.chars_for(share).max(600));
        if !b.over(history, compact::TARGET) {
            return Ok(());
        }
    }
    if b.may_summarize(step) {
        let before = b.tokens(history);
        let cut = compact::budget_cut(history, b.chars_for(compact::KEEP_BUDGET));
        if let Some(cut) = cut {
            match summarize_into(ctx, parent, history, slot, cut).await {
                Ok(()) => {
                    b.summaries += 1;
                    b.last_summary_step = Some(step);
                    let after = b.tokens(history);
                    if after > before * 0.7 {
                        b.gave_up = true;
                        ctx.emit(
                            parent,
                            AgentEvent::Notice {
                                message: format!(
                                    "Le résumé n'a libéré que {:.0} % du contexte : Willy n'en refera pas d'autre dans ce tour.",
                                    (1.0 - after / before) * 100.0
                                ),
                            },
                        );
                    }
                }
                Err(e) if ctx.cancel.is_cancelled() => return Err(e),
                Err(e) => {
                    b.summary_failed = true;
                    ctx.emit(
                        parent,
                        AgentEvent::Notice {
                            message: format!(
                                "Résumé du contexte impossible ({e:#}). Willy raccourcit l'historique à la place."
                            ),
                        },
                    );
                }
            }
        }
    }
    if b.over(history, compact::HARD_LIMIT) {
        let dropped = drop_oldest(history, b.chars_for(compact::KEEP_BUDGET));
        if dropped > 0 {
            ctx.emit(
                parent,
                AgentEvent::Notice {
                    message: format!("Contexte plein : {dropped} anciens messages ont été retirés de ce que voit le modèle."),
                },
            );
        }
    }
    Ok(())
}

/// Retire les plus vieux messages (hors résumé) de l'historique envoyé au modèle.
/// Le journal de la session n'est pas touché.
fn drop_oldest(history: &mut Vec<Message>, keep_chars: usize) -> usize {
    let Some(cut) = compact::budget_cut(history, keep_chars) else { return 0 };
    let start = usize::from(history.first().is_some_and(|m| m.is_summary == Some(true)));
    let n = cut - start;
    history.drain(start..cut);
    let note = format!("[Willy] {n} anciens messages ont été retirés du contexte faute de place.");
    if start == 1 {
        history[0].content.push_str(&format!("\n\n{note}"));
    } else {
        history.insert(0, Message::user(note));
    }
    n
}

/// Faits suivis par Willy dans le journal de la session : plan, fichiers modifiés, commandes.
fn tracked_facts(ctx: &Ctx) -> compact::Facts {
    let plan = ctx.state.store.plan(&ctx.session_id).unwrap_or_default();
    let mut files: Vec<String> = Vec::new();
    let mut commands: Vec<String> = Vec::new();
    for m in ctx.state.store.all_messages(&ctx.session_id).unwrap_or_default() {
        for t in &m.message.tool_calls {
            let Ok(args) = serde_json::from_str::<Value>(&t.arguments) else { continue };
            match t.name.as_str() {
                "write_file" | "edit_file" => {
                    if let Some(p) = args["path"].as_str() {
                        if !files.iter().any(|f| f == p) {
                            files.push(p.to_string());
                        }
                    }
                }
                "bash" => {
                    if let Some(c) = args["command"].as_str() {
                        commands.push(tools::clip(c, 200));
                    }
                }
                _ => {}
            }
        }
    }
    let skip = commands.len().saturating_sub(8);
    let skip_files = files.len().saturating_sub(40);
    compact::Facts { plan, files_changed: files.split_off(skip_files), commands: commands.split_off(skip) }
}

/// Remplace `history[..cut]` par un résumé (mis à jour si `history[0]` en est déjà un).
/// Le résumé passe par le slot de l'agent résumé : son cache est de toute façon perdu.
async fn summarize_into(
    ctx: &Ctx,
    parent: Option<&str>,
    history: &mut Vec<Message>,
    slot: Option<u32>,
    cut: usize,
) -> Result<()> {
    ctx.emit(parent, AgentEvent::Compacting);
    let mut ep = ctx.settings.endpoint("summary");
    ep.slot = slot;
    let summary = compact::summarize(&ctx.state.http, &ep, &history[..cut], &ctx.cancel).await?;
    let facts = if parent.is_none() { compact::facts_text(&tracked_facts(ctx)) } else { String::new() };
    let until = if parent.is_none() { history[..cut].iter().rev().find_map(|m| m.db_id) } else { None };
    let mut msg = compact::summary_message(&summary, &facts, cut, until);
    msg.db_id = Some(ctx.state.store.add_message(&ctx.session_id, parent, &msg)?);
    history.splice(..cut, [msg]);
    ctx.emit(parent, AgentEvent::Compacted { summary: format!("{summary}{facts}"), covered: cut });
    Ok(())
}

/// `/compact` : résumé demandé par l'utilisateur.
pub async fn run_compact(ctx: Ctx) {
    ctx.emit(None, AgentEvent::TurnStart);
    let result = async {
        let mut history = ctx.state.store.history(&ctx.session_id)?;
        let Some(cut) = compact::cut_point(&history, 2) else { bail!("pas encore assez de messages à résumer") };
        summarize_into(&ctx, None, &mut history, main_endpoint(&ctx).slot, cut).await?;
        Ok::<_, anyhow::Error>(())
    }
    .await;
    if let Err(e) = result {
        let message = if ctx.cancel.is_cancelled() { "Interrompu.".to_string() } else { format!("{e:#}") };
        ctx.emit(None, AgentEvent::Error { message });
    }
    ctx.state.running.lock().unwrap().remove(&ctx.session_id);
    ctx.emit(None, AgentEvent::TurnEnd);
}

fn hash_of(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// Boucle repérée dans le flux : (message pour l'utilisateur, consigne pour le modèle).
fn loop_messages(kind: &llm::Looped) -> (String, String) {
    match kind {
        llm::Looped::Text => (
            "Boucle détectée : le modèle répétait le même passage. Réponse coupée avant la répétition, il reprend la suite.".into(),
            "[Willy] Ta réponse s'est mise à répéter le même passage en boucle : elle a été coupée juste avant \
             la répétition. Continue à partir de là sans répéter ce qui est déjà écrit, ou conclus."
                .into(),
        ),
        llm::Looped::Reasoning => (
            "Boucle détectée dans la réflexion du modèle : coupée, il répond sans réfléchir.".into(),
            "[Willy] Ta réflexion tournait en boucle et a été coupée. Réponds maintenant directement, \
             avec ce que tu sais déjà."
                .into(),
        ),
        llm::Looped::ToolArgs(name) => (
            format!("Boucle détectée dans l'appel à {name} : le modèle répétait le même contenu, appel annulé."),
            format!(
                "[Willy] Les arguments de ton appel à `{name}` répétaient le même passage en boucle : l'appel a \
                 été annulé. Refais-le sans répétition ; pour un long contenu, découpe-le en plusieurs morceaux."
            ),
        ),
    }
}

/// Clé d'un appel d'outil, pour repérer les répétitions à l'identique.
fn call_key(call: &ToolCall) -> String {
    let args = tools::parse_args(&call.arguments).map(|v| v.to_string()).unwrap_or_default();
    format!("{}:{args}", call.name)
}

pub(crate) async fn agent_loop(
    ctx: &Ctx,
    parent: Option<&str>,
    history: &mut Vec<Message>,
    specs: &[Value],
    ep: &Endpoint,
    max_steps: usize,
) -> Result<String> {
    let mut names: Vec<String> =
        specs.iter().filter_map(|t| t["function"]["name"].as_str().map(String::from)).collect();
    // Avec tool_search, les outils MCP ne sont pas dans la liste mais restent appelables.
    names.extend(mcp_tools(ctx).into_iter().map(|t| t.full_name));
    let system = system_prompt(ctx, parent.is_some());
    let mut last_text = String::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let (pinned, free_slots, parallel) = sub_slots(ctx);
    let mut blocked = 0;
    // Étapes d'affilée dont les résultats n'apportent rien de neuf, et lectures par fichier.
    let mut stale = 0;
    let mut outputs_seen: HashSet<u64> = HashSet::new();
    let mut reads: HashMap<String, usize> = HashMap::new();
    let mut budget = Budget::new(ep.context_window, &system, specs);
    // Boucles repérées dans le flux du modèle, consigne à lui donner à l'étape suivante, et
    // réflexion coupée après une boucle dans la réflexion.
    let mut loops = 0;
    let mut nudge: Option<String> = None;
    let quiet = Endpoint { thinking: Some(false), ..ep.clone() };
    let mut ep: &Endpoint = ep;

    for step in 0..max_steps {
        manage_context(ctx, parent, history, ep.slot, &mut budget, step).await?;
        // Dernier tour, ou le modèle tourne en rond : plus d'outils, il doit conclure.
        let final_round = step + 1 == max_steps || blocked >= 3 || stale >= 4 || loops >= 2;
        let mut msgs = vec![Message::system(system.clone())];
        msgs.extend(prepare_history(history));
        if let Some(n) = nudge.take() {
            msgs.push(Message::user(n));
        }
        if final_round {
            msgs.push(Message::user(
                "[Willy] Stop using tools now. Give your final answer with what you have found so far, \
                 and say clearly what is missing or uncertain."
                    .into(),
            ));
        }
        let tools_now: &[Value] = if final_round { &[] } else { specs };

        let mut retried = false;
        let completion = loop {
            let result = llm::complete(&ctx.state.http, ep, &msgs, tools_now, &ctx.cancel, |d| match d {
                llm::Delta::Text(text) => ctx.emit(parent, AgentEvent::TextDelta { text }),
                llm::Delta::Reasoning(text) => ctx.emit(parent, AgentEvent::ReasoningDelta { text }),
                llm::Delta::Progress { processed, total, cache } => {
                    ctx.emit(parent, AgentEvent::PromptProgress { processed, total, cache })
                }
            })
            .await;
            match result {
                Err(e) if !retried && !ctx.cancel.is_cancelled() && llm::is_parse_failure(&e) => {
                    retried = true;
                    ctx.emit(parent, AgentEvent::ClearText);
                    if parent.is_none() {
                        let message = "Le serveur n'a pas su lire la réponse du modèle (appel d'outil mal formé) : nouvel essai.".into();
                        ctx.emit(None, AgentEvent::Notice { message });
                    }
                }
                result => break result?,
            }
        };

        let mut content = completion.content;
        let mut calls = if final_round { Vec::new() } else { completion.tool_calls };
        let looped = completion.looped;
        if completion.truncated && parent.is_none() {
            let message = "Réponse coupée : le modèle a atteint sa limite de tokens par réponse (réglages du modèle).".into();
            ctx.emit(None, AgentEvent::Notice { message });
        }
        if let Some(kind) = &looped {
            loops += 1;
            if *kind == llm::Looped::Text {
                // Le texte affiché contenait la répétition : on remet la partie gardée.
                ctx.emit(parent, AgentEvent::ClearText);
                if !content.is_empty() {
                    ctx.emit(parent, AgentEvent::TextDelta { text: content.clone() });
                }
            }
            if *kind == llm::Looped::Reasoning {
                ep = &quiet;
            }
            let (notice, hint) = loop_messages(kind);
            if parent.is_none() {
                let message = if loops >= 3 { "Le modèle reste en boucle : tour arrêté.".to_string() } else { notice };
                ctx.emit(None, AgentEvent::Notice { message });
            }
            nudge = Some(hint);
        }
        if calls.is_empty() && !final_round && looped.is_none() {
            let inline = llm::extract_inline_tool_calls(&content, &names);
            if !inline.is_empty() {
                calls = inline;
                content.clear();
                ctx.emit(parent, AgentEvent::ClearText);
            }
        }
        if let (Some(p), false) = (completion.prompt_tokens, final_round) {
            budget.calibrate(&msgs[1..], p);
        }
        // Un flux coupé n'a pas de mesures : on garde celles de l'appel précédent.
        if parent.is_none() && looped.is_none() {
            if let Some(p) = completion.prompt_tokens {
                let usage = context_usage(&system, specs, &msgs[1..], Some(p), ep.context_window);
                ctx.emit(None, AgentEvent::Usage { usage });
            }
            ctx.emit(None, AgentEvent::Stats { stats: completion.stats.clone() });
        }
        if looped.is_some() && content.trim().is_empty() {
            ctx.emit(parent, AgentEvent::AssistantEnd);
            if loops >= 3 {
                return Ok(last_text);
            }
            continue;
        }

        let mut assistant = Message {
            role: "assistant".into(),
            content: content.clone(),
            tool_calls: calls.clone(),
            ..Default::default()
        };
        assistant.db_id = Some(ctx.state.store.add_message(&ctx.session_id, parent, &assistant)?);
        history.push(assistant);
        ctx.emit(parent, AgentEvent::AssistantEnd);
        if !content.trim().is_empty() {
            last_text = content;
        }
        if looped.is_some() {
            if loops >= 3 {
                return Ok(last_text);
            }
            continue;
        }
        if calls.is_empty() {
            return Ok(last_text);
        }

        // Les appels `task` consécutifs tournent en parallèle, dans la limite des slots du serveur.
        let mut anything_new = false;
        let mut i = 0;
        while i < calls.len() {
            let mut j = i + 1;
            if calls[i].name == "task" {
                while j < calls.len() && calls[j].name == "task" && j - i < parallel {
                    j += 1;
                }
            }
            let group = &calls[i..j];
            for call in group {
                ctx.emit(
                    parent,
                    AgentEvent::ToolCall { id: call.id.clone(), name: call.name.clone(), arguments: call.arguments.clone() },
                );
            }
            let counts: Vec<usize> = group
                .iter()
                .map(|call| {
                    let c = seen.entry(call_key(call)).or_insert(0);
                    *c += 1;
                    *c
                })
                .collect();
            blocked += counts.iter().filter(|n| **n > 2).count();
            let results = futures_util::future::join_all(group.iter().zip(counts).enumerate().map(|(k, (call, n))| {
                // Un slot par sous-agent, en évitant le slot 0 s'il est réservé.
                let sub_slot = pinned.then(|| 1 + (k as u32) % free_slots);
                async move {
                    if n > 2 {
                        // Les petits modèles tournent parfois en rond : on les arrête.
                        return Err(anyhow!(
                            "tu as déjà fait exactement cet appel {} fois avec le même résultat. \
                             Change d'approche (autre outil, autres arguments) ou donne ta réponse avec ce que tu sais.",
                            n - 1
                        ));
                    }
                    run_tool(ctx, parent, call, sub_slot).await
                }
            }))
            .await;
            for (call, result) in group.iter().zip(results) {
                let (out, is_error) = match result {
                    Ok(s) => (s, false),
                    Err(e) if ctx.cancel.is_cancelled() => return Err(e),
                    Err(e) => (format!("Erreur : {e:#}"), true),
                };
                let mut out = tools::clip(&out, budget.tool_cap(&call.name));
                anything_new |= outputs_seen.insert(hash_of(&out));
                if call.name == "read_file" && !is_error {
                    let path = tools::parse_args(&call.arguments).ok().and_then(|a| a["path"].as_str().map(String::from));
                    let n = reads.entry(path.unwrap_or_default()).or_insert(0);
                    *n += 1;
                    if *n == 4 {
                        out.push_str(
                            "\n\n[Willy] Tu as déjà lu ce fichier 4 fois dans ce tour. Ce que tu cherches y est \
                             peut-être déjà : relis tes résultats précédents ou utilise grep.",
                        );
                    }
                }
                let mut msg = Message::tool_result(&call.id, &call.name, out.clone(), is_error);
                msg.db_id = Some(ctx.state.store.add_message(&ctx.session_id, parent, &msg)?);
                history.push(msg);
                ctx.emit(parent, AgentEvent::ToolResult { id: call.id.clone(), content: out, is_error });
            }
            i = j;
        }
        // Un plan assez long a été écrit : l'orchestrateur prend la suite.
        if parent.is_none() && ctx.state.handoff.lock().unwrap().contains_key(&ctx.session_id) {
            return Ok(last_text);
        }
        stale = if anything_new { 0 } else { stale + 1 };
        if stale == 2 {
            if let Some(last) = history.last_mut() {
                last.content.push_str(
                    "\n\n[Willy] Tes dernières étapes n'ont rien appris de nouveau. Change d'approche, \
                     ou réponds avec ce que tu sais déjà.",
                );
            }
        }
    }
    bail!("limite de {max_steps} étapes atteinte, relance-moi pour continuer")
}

/// Sous-agents en parallèle : dans la limite des slots, moins celui réservé à l'agent principal.
/// Renvoie (slot 0 réservé, slots libres, sous-agents en même temps).
pub(crate) fn sub_slots(ctx: &Ctx) -> (bool, u32, usize) {
    let sub_ep = ctx.settings.endpoint("subagent");
    let pinned = ctx.settings.pin_slots && sub_ep.slots > 1;
    let free_slots = if pinned { sub_ep.slots - 1 } else { sub_ep.slots };
    (pinned, free_slots.max(1), ctx.settings.parallel_agents.max(1).min(free_slots.max(1)) as usize)
}

/// Indirection nécessaire pour qu'une fonction async puisse s'appeler elle-même (sous-agents).
fn sub_agent_loop<'a>(
    ctx: &'a Ctx,
    parent: &'a str,
    history: &'a mut Vec<Message>,
    specs: &'a [Value],
    ep: &'a Endpoint,
) -> Pin<Box<dyn Future<Output = Result<String>> + Send + 'a>> {
    Box::pin(agent_loop(ctx, Some(parent), history, specs, ep, SUB_MAX_STEPS))
}

pub(crate) async fn run_tool(ctx: &Ctx, parent: Option<&str>, call: &ToolCall, sub_slot: Option<u32>) -> Result<String> {
    let mut args = tools::parse_args(&call.arguments)?;
    tools::validate_args(&call.name, &mut args)?;
    match call.name.as_str() {
        "todo_write" => {
            let items: Vec<TodoItem> = serde_json::from_value(args["todos"].clone())
                .map_err(|e| anyhow!("liste de tâches invalide : {e}"))?;
            ctx.state.store.set_plan(&ctx.session_id, &items)?;
            let n = items.len();
            let handoff = parent.is_none() && crate::orchestrator::should_take_over(ctx, &items);
            if handoff {
                ctx.state.handoff.lock().unwrap().insert(ctx.session_id.clone(), items.clone());
            }
            ctx.emit(None, AgentEvent::Plan { items });
            Ok(if handoff {
                format!("Plan enregistré ({n} étapes). Willy va exécuter chaque étape avec un sous-agent.")
            } else {
                format!("Plan mis à jour ({n} tâches).")
            })
        }
        "search_docs" => {
            let query = args["query"].as_str().ok_or_else(|| anyhow!("argument manquant : query"))?;
            let limit = args["limit"].as_u64().unwrap_or(6).clamp(1, 20) as usize;
            let project_id = ctx.state.store.session(&ctx.session_id)?.project_id;
            ensure_index(ctx, &project_id).await?;
            let hits = crate::index::search(&ctx.state.store, &ctx.state.http, &ctx.settings, &project_id, query, limit)
                .await?;
            Ok(crate::index::format_hits(&hits))
        }
        "task" => {
            let prompt = args["prompt"].as_str().ok_or_else(|| anyhow!("argument manquant : prompt"))?;
            let first = Message::user(prompt.to_string());
            ctx.state.store.add_message(&ctx.session_id, Some(&call.id), &first)?;
            let mut sub_history = vec![first];
            let research = args["mode"] == "research";
            let base = if research { tools::read_only_specs() } else { tools::specs(false) };
            let specs = with_mcp(ctx, base, research);
            let mut sub_ep = ctx.settings.endpoint("subagent");
            sub_ep.slot = sub_slot;
            let report = sub_agent_loop(ctx, &call.id, &mut sub_history, &specs, &sub_ep).await?;
            Ok(if report.trim().is_empty() { "(le sous-agent n'a rien renvoyé)".into() } else { report })
        }
        "tool_search" => {
            let query = args["query"].as_str().unwrap_or_default();
            Ok(crate::mcp::search(&mcp_tools(ctx), query))
        }
        name if name.starts_with("mcp__") => {
            let tool = mcp_tools(ctx)
                .into_iter()
                .find(|t| t.full_name == name)
                .ok_or_else(|| anyhow!("outil MCP inconnu : {name}. Utilise tool_search pour trouver le bon nom."))?;
            if !tool.read_only && needs_permission_for(ctx, name, Access::Exec) {
                let title = format!("Outil MCP {} : {}", tool.server, tool.name);
                let detail = serde_json::to_string_pretty(&args).unwrap_or_default();
                if !ask_permission(ctx, parent, name, title, tools::clip(&detail, 4000)).await {
                    bail!("l'utilisateur a refusé cette action");
                }
            }
            ctx.state.mcp.call(&project_root(ctx), &tool, &args).await
        }
        name => {
            let target = args["path"].as_str().map(|p| tools::resolve(&ctx.root, p));
            if let (Some(path), "edit_file" | "write_file") = (&target, name) {
                if path.is_file() && !is_known_file(ctx, path) {
                    bail!(
                        "{} existe déjà et tu ne l'as pas lu dans cette session : lis-le avec read_file avant de le modifier",
                        args["path"].as_str().unwrap_or_default()
                    );
                }
            }
            if needs_permission(ctx, name) {
                let (title, detail) = tools::describe(name, &args);
                if !ask_permission(ctx, parent, name, title, detail).await {
                    bail!("l'utilisateur a refusé cette action");
                }
            }
            let out = tools::execute(name, &args, &ctx.root, &ctx.cancel).await?;
            if let (Some(path), "read_file" | "edit_file" | "write_file") = (&target, name) {
                remember_file(ctx, path);
            }
            Ok(out)
        }
    }
}

fn remember_file(ctx: &Ctx, path: &std::path::Path) {
    ctx.state.known_files.lock().unwrap().entry(ctx.session_id.clone()).or_default().insert(path.to_path_buf());
}

fn is_known_file(ctx: &Ctx, path: &std::path::Path) -> bool {
    ctx.state.known_files.lock().unwrap().get(&ctx.session_id).is_some_and(|s| s.contains(path))
}

/// Met l'index à jour avant une recherche, sauf si une indexation tourne déjà
/// (on cherche alors dans ce qui est déjà indexé).
async fn ensure_index(ctx: &Ctx, project_id: &str) -> Result<()> {
    if !ctx.state.indexing.lock().unwrap().insert(project_id.to_string()) {
        return Ok(());
    }
    // L'index couvre le dossier du projet, même si la session travaille dans un worktree.
    let root = std::path::PathBuf::from(ctx.state.store.project(project_id)?.path);
    let r = crate::index::sync(&ctx.state.store, &ctx.state.http, &ctx.settings, project_id, &root, &|_| {}).await;
    ctx.state.indexing.lock().unwrap().remove(project_id);
    r.map(|_| ())
}

fn needs_permission(ctx: &Ctx, name: &str) -> bool {
    needs_permission_for(ctx, name, tools::access(name))
}

fn needs_permission_for(ctx: &Ctx, name: &str, access: Access) -> bool {
    // Le mode est relu à chaque fois : l'utilisateur peut le changer pendant un tour.
    let mode = ctx
        .state
        .store
        .session(&ctx.session_id)
        .ok()
        .and_then(|s| s.permission_mode)
        .or_else(|| ctx.state.store.settings().map(|s| s.permission_mode).ok())
        .unwrap_or_else(|| "manual".into());
    let ask = match (mode.as_str(), access) {
        (_, Access::Read) => false,
        ("full", _) => false,
        ("auto", Access::Edit) => false,
        _ => true,
    };
    ask && !ctx
        .state
        .always_allowed
        .lock()
        .unwrap()
        .get(&ctx.session_id)
        .is_some_and(|s| s.contains(name))
}

async fn ask_permission(ctx: &Ctx, parent: Option<&str>, tool: &str, title: String, detail: String) -> bool {
    let request_id = uuid::Uuid::new_v4().to_string();
    let (tx, rx) = oneshot::channel::<String>();
    ctx.state.pending.lock().unwrap().insert(request_id.clone(), tx);
    ctx.emit(
        parent,
        AgentEvent::PermissionRequest { request_id: request_id.clone(), tool: tool.into(), title, detail },
    );
    let decision = tokio::select! {
        r = rx => r.unwrap_or_else(|_| "deny".into()),
        _ = ctx.cancel.cancelled() => "deny".into(),
    };
    ctx.state.pending.lock().unwrap().remove(&request_id);
    if decision == "always" {
        ctx.state
            .always_allowed
            .lock()
            .unwrap()
            .entry(ctx.session_id.clone())
            .or_default()
            .insert(tool.to_string());
    }
    let allowed = decision != "deny";
    ctx.emit(parent, AgentEvent::PermissionResolved { request_id, allowed });
    allowed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use std::sync::Mutex;

    /// Un tour complet contre un serveur Ollama local : `cargo test -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn full_turn_reads_a_file() {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("notes.txt"), "Le mot secret est : pamplemousse.\n").unwrap();

        let store = Store::open(&dir.join("test.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let session = store.create_session(&project.id).unwrap();
        let settings = test_settings();
        store.save_settings(&settings).unwrap();
        let state = Arc::new(AppState::new(store, dir.clone()));

        let events: Arc<Mutex<Vec<EventEnvelope>>> = Arc::default();
        let sink = events.clone();
        let ctx = Ctx {
            emitter: Arc::new(move |e| sink.lock().unwrap().push(e)),
            state: state.clone(),
            session_id: session.id.clone(),
            root: dir.clone(),
            settings,
            cancel: CancellationToken::new(),
        };
        run_turn(ctx, "Read notes.txt with the read_file tool and tell me the secret word.".into(), vec![]).await;

        let msgs = state.store.all_messages(&session.id).unwrap();
        for m in &msgs {
            println!("{:?} {} {:?} {}", m.parent, m.message.role, m.message.tool_calls.iter().map(|t| &t.name).collect::<Vec<_>>(), m.message.content.chars().take(120).collect::<String>());
        }
        let evs = events.lock().unwrap();
        assert!(matches!(evs.first().map(|e| &e.event), Some(AgentEvent::TurnStart)));
        assert!(matches!(evs.last().map(|e| &e.event), Some(AgentEvent::TurnEnd)));
        assert!(msgs.iter().any(|m| m.message.tool_calls.iter().any(|t| t.name == "read_file")), "read_file jamais appelé");
        let last = msgs.last().unwrap();
        assert_eq!(last.message.role, "assistant");
        assert!(last.message.content.to_lowercase().contains("pamplemousse"), "réponse finale : {}", last.message.content);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    #[ignore]
    async fn sub_agent_reports_back() {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        std::fs::write(dir.join("docs/a.md"), "Projet Willy. Couleur : orange.\n").unwrap();
        let store = Store::open(&dir.join("test.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let session = store.create_session(&project.id).unwrap();
        let settings = test_settings();
        store.save_settings(&settings).unwrap();
        let state = Arc::new(AppState::new(store, dir.clone()));
        let ctx = Ctx {
            emitter: Arc::new(|_| {}),
            state: state.clone(),
            session_id: session.id.clone(),
            root: dir.clone(),
            settings,
            cancel: CancellationToken::new(),
        };
        run_turn(ctx, "Use the task tool to start a sub-agent whose prompt is: 'Read docs/a.md and report the colour it mentions.' Then tell me the colour.".into(), vec![]).await;
        let msgs = state.store.all_messages(&session.id).unwrap();
        for m in &msgs {
            println!("{:?} {} {:?} {}", m.parent.as_deref().map(|p| &p[..8.min(p.len())]), m.message.role, m.message.tool_calls.iter().map(|t| &t.name).collect::<Vec<_>>(), m.message.content.chars().take(100).collect::<String>().replace('\n', " "));
        }
        assert!(msgs.iter().any(|m| m.parent.is_some()), "aucun message de sous-agent");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    #[ignore]
    async fn compaction_keeps_full_log_but_shortens_model_history() {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("test.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let session = store.create_session(&project.id).unwrap();
        store.save_settings(&test_settings()).unwrap();
        let facts = [
            "Le projet s'appelle Atlas.",
            "La base de données est PostgreSQL 17.",
            "Le déploiement se fait le jeudi.",
            "La couleur de la marque est le vert sapin.",
            "Le client principal est la mairie de Lyon.",
        ];
        for f in facts {
            store.add_message(&session.id, None, &Message::user(format!("Retiens ceci : {f}"))).unwrap();
            let a = Message { role: "assistant".into(), content: format!("Noté : {f}"), ..Default::default() };
            store.add_message(&session.id, None, &a).unwrap();
        }
        let state = Arc::new(AppState::new(store, dir.clone()));
        let ctx = Ctx {
            emitter: Arc::new(|_| {}),
            state: state.clone(),
            session_id: session.id.clone(),
            root: dir.clone(),
            settings: test_settings(),
            cancel: CancellationToken::new(),
        };
        run_compact(ctx).await;

        let history = state.store.history(&session.id).unwrap();
        println!("--- historique vu par le modèle ({} messages)", history.len());
        for m in &history {
            println!("{} | {}", m.role, m.content.chars().take(400).collect::<String>().replace('\n', " / "));
        }
        assert_eq!(history.len(), 3, "résumé + 2 messages récents");
        assert_eq!(history[0].is_summary, Some(true));
        assert!(history[2].content.contains("Lyon"));
        assert_eq!(state.store.all_messages(&session.id).unwrap().len(), 11, "le journal complet est conservé");
        std::fs::remove_dir_all(&dir).ok();
    }

    // --- Gestion du contexte, contre un faux serveur (pas besoin de modèle) ---

    use crate::mock_llm::{is_summary_request, MockLlm, Reply};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Run {
        state: Arc<AppState>,
        session: String,
        events: Arc<Mutex<Vec<EventEnvelope>>>,
        dir: PathBuf,
    }

    /// Une session dont le projet contient un gros fichier, et un tour exécuté contre `mock`.
    async fn run_against(mock: &MockLlm, window: u32, prompt: &str) -> Run {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let big: String = (0..4000).map(|i| format!("ligne {i:05} : du contenu de remplissage pour le test\n")).collect();
        std::fs::write(dir.join("big.txt"), big).unwrap();
        let store = Store::open(&dir.join("test.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let session = store.create_session(&project.id).unwrap();
        let settings = Settings::single("openai", &mock.url, "mock", window);
        store.save_settings(&settings).unwrap();
        let state = Arc::new(AppState::new(store, dir.clone()));
        let events: Arc<Mutex<Vec<EventEnvelope>>> = Arc::default();
        let sink = events.clone();
        let ctx = Ctx {
            emitter: Arc::new(move |e| sink.lock().unwrap().push(e)),
            state: state.clone(),
            session_id: session.id.clone(),
            root: dir.clone(),
            settings,
            cancel: CancellationToken::new(),
        };
        run_turn(ctx, prompt.into(), vec![]).await;
        Run { state, session: session.id, events, dir }
    }

    /// Le modèle lit `big.txt` morceau par morceau pendant `steps` étapes, puis conclut.
    fn reader(steps: usize, summary: Reply) -> impl Fn(&Value, usize) -> Reply + Send + Sync + 'static {
        let k = AtomicUsize::new(0);
        move |req, _| {
            if is_summary_request(req) {
                return summary.clone();
            }
            let i = k.fetch_add(1, Ordering::SeqCst);
            if i < steps && req.get("tools").is_some() {
                Reply::call("read_file", serde_json::json!({"path": "big.txt", "offset": i * 200 + 1, "limit": 200}))
            } else {
                Reply::text("Fini : big.txt contient des lignes numérotées.")
            }
        }
    }

    /// Taille du plus gros prompt envoyé, en tokens (~3,5 caractères par token).
    fn biggest_prompt(mock: &MockLlm) -> usize {
        mock.requests.lock().unwrap().iter().map(|r| (r.to_string().len() as f64 / 3.5) as usize).max().unwrap_or(0)
    }

    fn final_text(run: &Run) -> String {
        let msgs = run.state.store.all_messages(&run.session).unwrap();
        msgs.iter().rev().find(|m| m.parent.is_none() && m.message.role == "assistant").map(|m| m.message.content.clone()).unwrap_or_default()
    }

    #[tokio::test]
    async fn long_task_compacts_at_most_twice_and_always_fits() {
        let window = 8192;
        let mock = MockLlm::start(reader(30, Reply::text("Requests: lire big.txt. Current state: lecture en cours."))).await;
        let run = run_against(&mock, window, "Lis big.txt en entier, morceau par morceau.").await;

        let summaries = mock.count(is_summary_request);
        let biggest = biggest_prompt(&mock);
        let evs = run.events.lock().unwrap();
        let errors: Vec<_> = evs.iter().filter_map(|e| match &e.event { AgentEvent::Error { message } => Some(message.clone()), _ => None }).collect();
        println!("requêtes={} résumés={summaries} plus gros prompt≈{biggest} tokens", mock.requests.lock().unwrap().len());
        assert!(errors.is_empty(), "erreurs : {errors:?}");
        assert!(summaries <= compact::MAX_PER_TURN, "{summaries} résumés dans le tour");
        assert!(biggest < window as usize, "un prompt de {biggest} tokens dépasse la fenêtre de {window}");
        assert!(final_text(&run).starts_with("Fini"));
        std::fs::remove_dir_all(&run.dir).ok();
    }

    #[tokio::test]
    async fn failed_summary_is_not_retried_and_the_turn_still_ends() {
        let window = 8192;
        let mock = MockLlm::start(reader(30, Reply::fail(500))).await;
        let run = run_against(&mock, window, "Lis big.txt en entier, morceau par morceau.").await;

        let summaries = mock.count(is_summary_request);
        let biggest = biggest_prompt(&mock);
        let evs = run.events.lock().unwrap();
        let notices = evs.iter().filter(|e| matches!(e.event, AgentEvent::Notice { .. })).count();
        println!("requêtes={} résumés={summaries} notices={notices} plus gros prompt≈{biggest}", mock.requests.lock().unwrap().len());
        assert_eq!(summaries, 1, "le résumé en échec a été retenté");
        assert!(notices >= 1);
        assert!(biggest < window as usize, "un prompt de {biggest} tokens dépasse la fenêtre de {window}");
        assert!(final_text(&run).starts_with("Fini"));
        std::fs::remove_dir_all(&run.dir).ok();
    }

    // --- Boucles dans le flux du modèle ---

    const LOOPING: &str = "Le réseau d'échange permet aux opérateurs de s'interconnecter localement, \
        ce qui réduit la latence et les coûts de transit pour tout le monde. ";

    fn notices(run: &Run) -> Vec<String> {
        let evs = run.events.lock().unwrap();
        evs.iter().filter_map(|e| match &e.event { AgentEvent::Notice { message } => Some(message.clone()), _ => None }).collect()
    }

    fn last_user_text(req: &Value) -> String {
        let msgs = req["messages"].as_array().unwrap();
        msgs.iter().rev().find(|m| m["role"] == "user").and_then(|m| m["content"].as_str()).unwrap_or("").to_string()
    }

    #[tokio::test]
    async fn looping_text_is_cut_and_the_model_resumes() {
        let mock = MockLlm::start(|_req, n| {
            if n == 0 {
                Reply::text(&format!("Voici l'article.\n\n{}", LOOPING.repeat(30)))
            } else {
                Reply::text("Fini.")
            }
        })
        .await;
        let run = run_against(&mock, 32768, "Écris un article sur les IX.").await;

        let reqs = mock.requests.lock().unwrap().clone();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0]["max_tokens"], serde_json::json!(AGENT_MAX_TOKENS));
        assert!(last_user_text(&reqs[1]).starts_with("[Willy] Ta réponse s'est mise à répéter"));
        // L'historique ne garde qu'une copie du passage.
        let msgs = run.state.store.all_messages(&run.session).unwrap();
        let cut = &msgs.iter().find(|m| m.message.role == "assistant").unwrap().message.content;
        assert_eq!(cut.matches("réduit la latence").count(), 1, "{cut}");
        assert!(notices(&run).iter().any(|n| n.starts_with("Boucle détectée")));
        assert_eq!(final_text(&run), "Fini.");
        std::fs::remove_dir_all(&run.dir).ok();
    }

    #[tokio::test]
    async fn looping_reasoning_turns_thinking_off() {
        let mock = MockLlm::start(|_req, n| {
            if n == 0 {
                Reply { reasoning: LOOPING.repeat(30), ..Default::default() }
            } else {
                Reply::text("Fini.")
            }
        })
        .await;
        let run = run_against(&mock, 32768, "Écris un article sur les IX.").await;

        let reqs = mock.requests.lock().unwrap().clone();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[1]["chat_template_kwargs"]["enable_thinking"], serde_json::json!(false));
        assert!(last_user_text(&reqs[1]).starts_with("[Willy] Ta réflexion tournait en boucle"));
        assert_eq!(final_text(&run), "Fini.");
        std::fs::remove_dir_all(&run.dir).ok();
    }

    #[tokio::test]
    async fn looping_tool_arguments_cancel_the_call() {
        let mock = MockLlm::start(|_req, n| {
            if n == 0 {
                Reply::call("write_file", serde_json::json!({"path": "article.md", "content": LOOPING.repeat(30)}))
            } else {
                Reply::text("Fini.")
            }
        })
        .await;
        let run = run_against(&mock, 32768, "Écris un article dans article.md.").await;

        assert!(!run.dir.join("article.md").exists(), "l'appel en boucle a été exécuté");
        let reqs = mock.requests.lock().unwrap().clone();
        assert!(last_user_text(&reqs[1]).contains("`write_file`"));
        assert!(notices(&run).iter().any(|n| n.contains("write_file")));
        assert_eq!(final_text(&run), "Fini.");
        std::fs::remove_dir_all(&run.dir).ok();
    }

    #[tokio::test]
    async fn a_model_that_keeps_looping_is_stopped() {
        let mock = MockLlm::start(|_req, _| Reply::text(&format!("Début. {}", LOOPING.repeat(30)))).await;
        let run = run_against(&mock, 32768, "Écris un article sur les IX.").await;

        assert_eq!(mock.requests.lock().unwrap().len(), 3);
        // La deuxième relance se fait sans outils : le modèle doit conclure.
        assert!(mock.requests.lock().unwrap()[2].get("tools").is_none());
        assert!(notices(&run).iter().any(|n| n.contains("tour arrêté")));
        let evs = run.events.lock().unwrap();
        assert!(!evs.iter().any(|e| matches!(e.event, AgentEvent::Error { .. })));
        drop(evs);
        std::fs::remove_dir_all(&run.dir).ok();
    }

    #[tokio::test]
    async fn unparsable_model_output_is_retried_once() {
        let bad = "The model produced output that does not match the expected peg-native format";
        let mock = MockLlm::start(move |_req, n| if n == 0 { Reply::stream_error("<tool_call>{", bad) } else { Reply::text("Fini.") }).await;
        let run = run_against(&mock, 32768, "Bonjour").await;
        assert_eq!(mock.requests.lock().unwrap().len(), 2);
        assert_eq!(final_text(&run), "Fini.");
        let evs = run.events.lock().unwrap();
        assert!(evs.iter().any(|e| matches!(e.event, AgentEvent::ClearText)));
        assert!(!evs.iter().any(|e| matches!(e.event, AgentEvent::Error { .. })));
        drop(evs);
        // Une seconde erreur du même genre n'est pas retentée sans fin.
        let mock = MockLlm::start(move |_req, _| Reply::stream_error("", bad)).await;
        let run = run_against(&mock, 32768, "Bonjour").await;
        assert_eq!(mock.requests.lock().unwrap().len(), 2);
        assert!(run.events.lock().unwrap().iter().any(|e| matches!(e.event, AgentEvent::Error { .. })));
        std::fs::remove_dir_all(&run.dir).ok();
    }

    #[tokio::test]
    async fn sloppy_edit_flow_still_lands() {
        let script = |req: &Value, _n: usize| -> Reply {
            // L'état se déduit des résultats d'outils déjà reçus.
            let tool_results: Vec<String> = req["messages"].as_array().unwrap().iter()
                .filter(|m| m["role"] == "tool").map(|m| m["content"].as_str().unwrap_or("").to_string()).collect();
            let raw = |name: &str, args: &str| Reply { calls: vec![(name.into(), args.into())], ..Default::default() };
            match tool_results.len() {
                0 => raw("write_file", r#"{"path": "app.py", "content": "def f():\n    return 1\n"}"#),
                // Écrit par l'agent lui-même : il le connaît, l'édition est permise sans relecture.
                1 => raw("edit_file", "{'path': 'app.py', 'old_string': 'return 1', 'new_string': 'return 2',}"),
                2 => raw("edit_file", r#"{"path": "other.py", "old_string": "x = 1", "new_string": "x = 2"}"#),
                3 => raw("read_file", r#"{"path": "other.py"}"#),
                // Mauvaise indentation : corrigée par la correspondance tolérante.
                4 => raw("edit_file", r#"{"path": "other.py", "old_string": "if True:\n  x = 1", "new_string": "if True:\n  x = 2"}"#),
                _ => Reply::text("Fini."),
            }
        };
        let mock = MockLlm::start(script).await;
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("other.py"), "if True:\n        x = 1\n").unwrap();
        let store = Store::open(&dir.join("test.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let session = store.create_session(&project.id).unwrap();
        let settings = Settings::single("openai", &mock.url, "mock", 32768);
        store.save_settings(&settings).unwrap();
        let state = Arc::new(AppState::new(store, dir.clone()));
        let ctx = Ctx { emitter: Arc::new(|_| {}), state: state.clone(), session_id: session.id.clone(), root: dir.clone(), settings, cancel: CancellationToken::new() };
        run_turn(ctx, "Modifie les fichiers.".into(), vec![]).await;

        let results: Vec<(bool, String)> = state.store.all_messages(&session.id).unwrap().into_iter()
            .filter(|m| m.message.role == "tool").map(|m| (m.message.is_error == Some(true), m.message.content)).collect();
        for r in &results { println!("{r:?}"); }
        assert!(!results[1].0, "édition avec JSON approximatif refusée : {}", results[1].1);
        assert!(results[2].0 && results[2].1.contains("read_file"), "édition sans lecture acceptée");
        assert!(!results[4].0, "indentation non tolérée : {}", results[4].1);
        assert_eq!(std::fs::read_to_string(dir.join("app.py")).unwrap(), "def f():\n    return 2\n");
        assert_eq!(std::fs::read_to_string(dir.join("other.py")).unwrap(), "if True:\n        x = 2\n");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn slots_are_pinned_and_sessions_get_a_model_title() {
        let script = |req: &Value, _n: usize| -> Reply {
            let system = req["messages"][0]["content"].as_str().unwrap_or("");
            if system.starts_with("Write a short title") {
                return Reply::text("« Lecture du fichier big. »");
            }
            let has_tool_result = req["messages"].as_array().unwrap().iter().any(|m| m["role"] == "tool");
            if system.starts_with("You are a sub-agent") {
                return Reply::text("Rapport : big.txt existe.");
            }
            if has_tool_result { Reply::text("Fini.") } else {
                Reply::call("task", serde_json::json!({"description": "voir", "prompt": "Regarde big.txt", "mode": "research"}))
            }
        };
        let mock = MockLlm::start(script).await;
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("test.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let session = store.create_session(&project.id).unwrap();
        let mut settings = Settings::single("openai", &mock.url, "mock", 32768);
        settings.servers[0].slots = 2;
        settings.parallel_agents = 2;
        settings.pin_slots = true;
        settings.roles.title.model = "petit".into();
        store.save_settings(&settings).unwrap();
        let state = Arc::new(AppState::new(store, dir.clone()));
        let events: Arc<Mutex<Vec<EventEnvelope>>> = Arc::default();
        let sink = events.clone();
        let ctx = Ctx { emitter: Arc::new(move |e| sink.lock().unwrap().push(e)), state: state.clone(), session_id: session.id.clone(), root: dir.clone(), settings, cancel: CancellationToken::new() };
        run_turn(ctx, "Regarde big.txt".into(), vec![]).await;
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;

        let reqs = mock.requests.lock().unwrap().clone();
        let by = |prefix: &str| reqs.iter().filter(|r| r["messages"][0]["content"].as_str().unwrap_or("").starts_with(prefix)).cloned().collect::<Vec<_>>();
        let main = by("You are Willy");
        let sub = by("You are a sub-agent");
        let title = by("Write a short title");
        assert!(main.iter().all(|r| r["id_slot"] == 0), "agent principal hors du slot 0");
        assert!(!sub.is_empty() && sub.iter().all(|r| r["id_slot"] == 1), "sous-agent hors du slot 1");
        let sub_tools: Vec<&str> = sub[0]["tools"].as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap()).collect();
        assert!(!sub_tools.contains(&"write_file") && !sub_tools.contains(&"bash"), "sous-agent de recherche avec outils d'écriture : {sub_tools:?}");
        assert_eq!(title.len(), 1);
        assert_eq!(title[0]["model"], "petit");
        assert_eq!(title[0]["chat_template_kwargs"]["enable_thinking"], false);
        assert_eq!(state.store.session(&session.id).unwrap().title, "Lecture du fichier big");
        assert!(events.lock().unwrap().iter().any(|e| matches!(e.event, AgentEvent::Stats { .. })));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn mcp_tools_are_found_with_tool_search_and_called() {
        let script = |req: &Value, _n: usize| -> Reply {
            let results: Vec<String> = req["messages"].as_array().unwrap().iter()
                .filter(|m| m["role"] == "tool").map(|m| m["content"].as_str().unwrap_or("").to_string()).collect();
            match results.len() {
                0 => Reply::call("tool_search", serde_json::json!({"query": "repeat text"})),
                1 => Reply::call("mcp__fake__echo", serde_json::json!({"text": "salut MCP"})),
                _ => Reply::text(&format!("Réponse : {}", results[1])),
            }
        };
        let mock = MockLlm::start(script).await;
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_mcp.py");
        let cfg = serde_json::json!({"mcpServers": {"fake": {"command": "python3", "args": [fixture], "env": {"FAKE_MCP_MANY": "1"}}}});
        std::fs::write(dir.join(".mcp.json"), cfg.to_string()).unwrap();
        let store = Store::open(&dir.join("test.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let session = store.create_session(&project.id).unwrap();
        let settings = Settings::single("openai", &mock.url, "mock", 32768);
        store.save_settings(&settings).unwrap();
        let state = Arc::new(AppState::new(store, dir.clone()));
        let ctx = Ctx { emitter: Arc::new(|_| {}), state: state.clone(), session_id: session.id.clone(), root: dir.clone(), settings, cancel: CancellationToken::new() };
        run_turn(ctx, "Répète salut".into(), vec![]).await;

        let reqs = mock.requests.lock().unwrap().clone();
        let names: Vec<String> = reqs[0]["tools"].as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect();
        assert!(names.contains(&"tool_search".to_string()), "{names:?}");
        assert!(!names.iter().any(|n| n.starts_with("mcp__")), "13 outils MCP auraient dû être remplacés : {names:?}");
        let msgs = state.store.all_messages(&session.id).unwrap();
        let tool_out: Vec<&str> = msgs.iter().filter(|m| m.message.role == "tool").map(|m| m.message.content.as_str()).collect();
        assert!(tool_out[0].starts_with("mcp__fake__echo"), "{}", tool_out[0]);
        assert_eq!(tool_out[1], "salut MCP");
        assert_eq!(msgs.last().unwrap().message.content, "Réponse : salut MCP");
        std::fs::remove_dir_all(&dir).ok();
    }
}
