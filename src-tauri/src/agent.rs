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

const MAIN_MAX_STEPS: usize = 60;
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
    fn emit(&self, parent: Option<&str>, event: AgentEvent) {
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
    let user = Message { role: "user".into(), content: text.clone(), attachments, context, ..Default::default() };
    ctx.state.store.add_message(&ctx.session_id, None, &user)?;
    ctx.state.store.maybe_set_title(&ctx.session_id, &text)?;
    let mut history = ctx.state.store.history(&ctx.session_id)?;
    let specs = tools::specs(true);
    let model = ctx.settings.model.clone();
    agent_loop(ctx, None, &mut history, &specs, &model, MAIN_MAX_STEPS).await?;
    Ok(())
}

fn system_prompt(ctx: &Ctx, sub_agent: bool) -> String {
    let date = chrono::Local::now().format("%Y-%m-%d");
    let root = ctx.root.display();
    let mut p = if sub_agent {
        format!(
            "You are a sub-agent of Willy, a local coding and research assistant. \
             Project folder: {root}. Today: {date}. OS: {os}.\n\n\
             Complete the task you are given using the tools, then reply with a concise final report \
             containing everything the main agent needs (file paths, findings, what you changed). \
             You cannot ask questions: make reasonable choices and state them.\n",
            os = std::env::consts::OS
        )
    } else {
        format!(
            "You are Willy, a coding and research assistant running locally on the user's machine. \
             Project folder: {root}. Today: {date}. OS: {os}.\n\n\
             Guidelines:\n\
             - Use the tools to look at files instead of guessing. Read a file before editing it.\n\
             - Paths are relative to the project folder.\n\
             - For tasks with 3 or more steps, keep a short plan with todo_write and update it as you go.\n\
             - Use task to hand a self-contained search or sub-task to a sub-agent; it only returns its final report.{par}\n\
             - Be concise. Answer in the user's language.\n\
             - When you are done, give a short summary of what you did.\n",
            os = std::env::consts::OS,
            par = if ctx.settings.parallel_agents > 1 {
                format!(
                    " Up to {} sub-agents run at the same time: call task several times in one reply for independent sub-tasks.",
                    ctx.settings.parallel_agents
                )
            } else {
                String::new()
            }
        )
    };
    for name in ["WILLY.md", "AGENTS.md", "CLAUDE.md"] {
        if let Ok(t) = std::fs::read_to_string(ctx.root.join(name)) {
            p.push_str(&format!("\nProject instructions ({name}):\n{}\n", tools::clip(&t, 6000)));
            break;
        }
    }
    p
}

/// Prépare l'historique pour le modèle et complète les appels d'outils restés sans réponse.
///
/// Les vieux résultats d'outils ne sont raccourcis que si l'historique approche la taille
/// du contexte : sinon le début du prompt reste identique d'un appel à l'autre, et
/// llama.cpp / Ollama réutilisent leur cache au lieu de tout recalculer.
fn prepare_history(history: &[Message], context_window: u32) -> Vec<Message> {
    let answered: HashSet<&str> = history.iter().filter_map(|m| m.tool_call_id.as_deref()).collect();
    let n = history.len();
    // Estimation grossière : ~3,5 caractères par token, on se garde 40 % de marge.
    let chars: usize = history.iter().map(|m| m.wire_content().len() + 50).sum();
    let budget = (context_window as usize) * 35 / 10 * 6 / 10;
    let squeeze = chars > budget;
    let mut out = Vec::with_capacity(n);
    for (i, m) in history.iter().enumerate() {
        let mut m = m.clone();
        if squeeze && m.role == "tool" && i + 8 < n && m.content.len() > 1500 {
            m.content = tools::clip(&m.content, 1500);
        }
        let calls = m.tool_calls.clone();
        out.push(m);
        for tc in calls {
            if !answered.contains(tc.id.as_str()) {
                out.push(Message::tool_result(&tc.id, &tc.name, "Interrompu par l'utilisateur.".into(), true));
            }
        }
    }
    out
}

fn needs_compaction(ctx: &Ctx, history: &[Message], last: Option<(u64, usize)>) -> bool {
    let estimate = match last {
        Some((p, len)) if len <= history.len() => p as usize + compact::estimate_tokens(&history[len..]),
        _ => compact::estimate_tokens(history) + 1500,
    };
    estimate as f64 > ctx.settings.context_window as f64 * compact::THRESHOLD
}

/// Remplace le début de l'historique par un résumé. Renvoie false s'il n'y avait rien à résumer.
async fn compact_history(
    ctx: &Ctx,
    parent: Option<&str>,
    history: &mut Vec<Message>,
    model: &str,
    keep: usize,
) -> Result<bool> {
    let Some(cut) = compact::cut_point(history, keep) else { return Ok(false) };
    ctx.emit(parent, AgentEvent::Compacting);
    let summary = compact::summarize(&ctx.state.http, &ctx.settings, model, &history[..cut], &ctx.cancel).await?;
    let until = if parent.is_none() { history[..cut].iter().rev().find_map(|m| m.db_id) } else { None };
    let mut msg = compact::summary_message(&summary, cut, until);
    msg.db_id = Some(ctx.state.store.add_message(&ctx.session_id, parent, &msg)?);
    history.splice(..cut, [msg]);
    ctx.emit(parent, AgentEvent::Compacted { summary, covered: cut });
    Ok(true)
}

/// `/compact` : résumé demandé par l'utilisateur.
pub async fn run_compact(ctx: Ctx) {
    ctx.emit(None, AgentEvent::TurnStart);
    let result = async {
        let mut history = ctx.state.store.history(&ctx.session_id)?;
        let model = ctx.settings.model.clone();
        if !compact_history(&ctx, None, &mut history, &model, 2).await? {
            bail!("pas encore assez de messages à résumer");
        }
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

/// Clé d'un appel d'outil, pour repérer les répétitions à l'identique.
fn call_key(call: &ToolCall) -> String {
    let args = serde_json::from_str::<Value>(&call.arguments).map(|v| v.to_string()).unwrap_or_default();
    format!("{}:{args}", call.name)
}

async fn agent_loop(
    ctx: &Ctx,
    parent: Option<&str>,
    history: &mut Vec<Message>,
    specs: &[Value],
    model: &str,
    max_steps: usize,
) -> Result<String> {
    let names: Vec<String> =
        specs.iter().filter_map(|t| t["function"]["name"].as_str().map(String::from)).collect();
    let system = system_prompt(ctx, parent.is_some());
    let mut last_text = String::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let parallel = ctx.settings.parallel_agents.max(1) as usize;
    let mut blocked = 0;
    // Tokens du dernier prompt et longueur de l'historique à ce moment-là.
    let mut last_usage: Option<(u64, usize)> = None;

    for step in 0..max_steps {
        if needs_compaction(ctx, history, last_usage) {
            match compact_history(ctx, parent, history, model, compact::KEEP_RECENT).await {
                Ok(_) => last_usage = None,
                Err(e) if ctx.cancel.is_cancelled() => return Err(e),
                // Sans résumé, prepare_history raccourcira les vieux résultats d'outils.
                Err(e) => ctx.emit(parent, AgentEvent::Error { message: format!("Résumé du contexte impossible : {e:#}") }),
            }
        }
        // Dernier tour, ou le modèle tourne en rond : plus d'outils, il doit conclure.
        let final_round = step + 1 == max_steps || blocked >= 3;
        let mut msgs = vec![Message::system(system.clone())];
        msgs.extend(prepare_history(history, ctx.settings.context_window));
        if final_round {
            msgs.push(Message::user(
                "[Willy] Stop using tools now. Give your final answer with what you have found so far, \
                 and say clearly what is missing or uncertain."
                    .into(),
            ));
        }
        let tools_now: &[Value] = if final_round { &[] } else { specs };

        let completion = llm::complete(&ctx.state.http, &ctx.settings, model, &msgs, tools_now, &ctx.cancel, |d| match d {
            llm::Delta::Text(text) => ctx.emit(parent, AgentEvent::TextDelta { text }),
            llm::Delta::Reasoning(text) => ctx.emit(parent, AgentEvent::ReasoningDelta { text }),
        })
        .await?;

        let mut content = completion.content;
        let mut calls = if final_round { Vec::new() } else { completion.tool_calls };
        if calls.is_empty() && !final_round {
            let inline = llm::extract_inline_tool_calls(&content, &names);
            if !inline.is_empty() {
                calls = inline;
                content.clear();
                ctx.emit(parent, AgentEvent::ClearText);
            }
        }
        if let Some(p) = completion.prompt_tokens {
            last_usage = Some((p, history.len()));
        }
        if let (Some(p), None) = (completion.prompt_tokens, parent) {
            ctx.emit(None, AgentEvent::Usage { prompt_tokens: p, context_window: ctx.settings.context_window });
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
        if calls.is_empty() {
            return Ok(last_text);
        }

        // Les appels `task` consécutifs tournent en parallèle, dans la limite des slots du serveur.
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
            let results = futures_util::future::join_all(group.iter().zip(counts).map(|(call, n)| {
                async move {
                    if n > 2 {
                        // Les petits modèles tournent parfois en rond : on les arrête.
                        return Err(anyhow!(
                            "tu as déjà fait exactement cet appel {} fois avec le même résultat. \
                             Change d'approche (autre outil, autres arguments) ou donne ta réponse avec ce que tu sais.",
                            n - 1
                        ));
                    }
                    run_tool(ctx, parent, call, model).await
                }
            }))
            .await;
            for (call, result) in group.iter().zip(results) {
                let (out, is_error) = match result {
                    Ok(s) => (s, false),
                    Err(e) if ctx.cancel.is_cancelled() => return Err(e),
                    Err(e) => (format!("Erreur : {e:#}"), true),
                };
                let out = tools::clip(&out, 12_000);
                let mut msg = Message::tool_result(&call.id, &call.name, out.clone(), is_error);
                msg.db_id = Some(ctx.state.store.add_message(&ctx.session_id, parent, &msg)?);
                history.push(msg);
                ctx.emit(parent, AgentEvent::ToolResult { id: call.id.clone(), content: out, is_error });
            }
            i = j;
        }
    }
    bail!("limite de {max_steps} étapes atteinte, relance-moi pour continuer")
}

/// Indirection nécessaire pour qu'une fonction async puisse s'appeler elle-même (sous-agents).
fn sub_agent_loop<'a>(
    ctx: &'a Ctx,
    parent: &'a str,
    history: &'a mut Vec<Message>,
    specs: &'a [Value],
    model: &'a str,
) -> Pin<Box<dyn Future<Output = Result<String>> + Send + 'a>> {
    Box::pin(agent_loop(ctx, Some(parent), history, specs, model, SUB_MAX_STEPS))
}

async fn run_tool(ctx: &Ctx, parent: Option<&str>, call: &ToolCall, model: &str) -> Result<String> {
    let args: Value = serde_json::from_str(&call.arguments)
        .map_err(|e| anyhow!("arguments JSON invalides ({e}) : {}", call.arguments))?;
    if !args.is_object() {
        bail!("les arguments doivent être un objet JSON");
    }
    match call.name.as_str() {
        "todo_write" => {
            let items: Vec<TodoItem> = serde_json::from_value(args["todos"].clone())
                .map_err(|e| anyhow!("liste de tâches invalide : {e}"))?;
            ctx.state.store.set_plan(&ctx.session_id, &items)?;
            let n = items.len();
            ctx.emit(None, AgentEvent::Plan { items });
            Ok(format!("Plan mis à jour ({n} tâches)."))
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
            let specs = tools::specs(false);
            let sub_model =
                if ctx.settings.subagent_model.trim().is_empty() { model } else { ctx.settings.subagent_model.as_str() };
            let report = sub_agent_loop(ctx, &call.id, &mut sub_history, &specs, sub_model).await?;
            Ok(if report.trim().is_empty() { "(le sous-agent n'a rien renvoyé)".into() } else { report })
        }
        name => {
            if needs_permission(ctx, name) {
                let (title, detail) = tools::describe(name, &args);
                if !ask_permission(ctx, parent, name, title, detail).await {
                    bail!("l'utilisateur a refusé cette action");
                }
            }
            tools::execute(name, &args, &ctx.root, &ctx.cancel).await
        }
    }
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
    // Le mode est relu à chaque fois : l'utilisateur peut le changer pendant un tour.
    let mode = ctx.state.store.settings().map(|s| s.permission_mode).unwrap_or_else(|_| "manual".into());
    let ask = match (mode.as_str(), tools::access(name)) {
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
}
