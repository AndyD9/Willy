//! Mode orchestrateur : un plan assez long est exécuté par Willy lui-même, une étape à la
//! fois, chacune par un sous-agent au contexte neuf. Un modèle local s'en sort bien sur une
//! tâche courte avec un contexte propre, mal sur une longue tâche où le contexte s'encombre.

use crate::agent::{self, Ctx, LoopEnd};
use crate::assess::{self, Finding, Status};
use crate::tools;
use crate::types::*;
use anyhow::{Result, anyhow};
use serde_json::json;

/// Nombre d'étapes à partir duquel un plan écrit par le modèle est confié à l'orchestrateur.
pub const MIN_STEPS: usize = 4;
/// Taille maximale du rapport d'une étape transmis aux étapes suivantes.
const REPORT_CHARS: usize = 1500;
/// Longueur de la raison d'un échec montrée à l'utilisateur.
const REASON_CHARS: usize = 300;
/// Nombre de fois où le modèle peut confier un nouveau plan après la vérification, dans un même tour.
const MAX_REPLANS: usize = 2;
/// Nombre de fois où l'agent principal est renvoyé au travail quand des exigences restent sans preuve.
const MAX_FOLLOWUPS: usize = 1;

/// Ce que devient un plan écrit par le modèle pendant une boucle d'agent.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PlanPolicy {
    /// Le plan reste au modèle : sous-agent, ou dernier passage de vérification.
    Keep,
    /// Confié à l'orchestrateur s'il est assez long (réglage « découpage automatique »).
    Auto,
    /// Toujours confié à l'orchestrateur (`/plan`).
    Always,
}

/// Le plan qui vient d'être écrit doit-il être exécuté par l'orchestrateur ?
/// Seulement un plan neuf (rien de terminé) : sinon c'est le modèle qui coche ses étapes.
pub fn should_take_over(ctx: &Ctx, policy: PlanPolicy, items: &[TodoItem]) -> bool {
    if items.is_empty() || items.iter().any(|i| i.status == "completed") {
        return false;
    }
    match policy {
        PlanPolicy::Keep => false,
        PlanPolicy::Auto => ctx.settings.auto_split && items.len() >= MIN_STEPS,
        PlanPolicy::Always => true,
    }
}

/// À la fin d'un tour : si l'agent a confié un plan à l'orchestrateur, l'exécuter, puis laisser
/// l'agent principal vérifier le résultat et répondre. S'il écrit un nouveau plan pendant la
/// vérification (il manque des choses), ce plan est exécuté à son tour, `MAX_REPLANS` fois au plus.
/// `policy` est celle du tour : elle vaut aussi pour les plans écrits pendant la vérification.
///
/// Quand l'agent conclut, sa conclusion est contrôlée sur preuves (`assess`) : les exigences de la
/// demande, listées avant le plan, doivent chacune être montrées par une sortie d'outil. S'il en
/// manque, l'agent est renvoyé au travail (`MAX_FOLLOWUPS` fois) ; ce qui reste sans preuve est
/// dit à l'utilisateur. Ce que l'utilisateur écrit pendant la vérification s'ajoute à la demande, et ses
/// exigences sont listées de nouveau.
pub(crate) async fn after_turn(ctx: &Ctx, history: &mut Vec<Message>, goal: &str, policy: PlanPolicy, end: LoopEnd) -> Result<()> {
    let LoopEnd { mut handoff, added, .. } = end;
    if handoff.is_none() {
        return Ok(());
    }
    let mut goal = agent::request_of_turn(goal, &added);
    // Les preuves : ce qui est enregistré après le dernier message déjà dans le journal.
    let since = history.iter().rev().find_map(|m| m.db_id).unwrap_or(0);
    let mut requirements = requirements(ctx, &goal).await?;
    let (mut replans, mut followups) = (0, 0);
    loop {
        if let Some(items) = handoff.take() {
            ctx.state.session(&ctx.session_id, |s| s.skipped.clear());
            if !run(ctx, history, items, &goal).await? {
                return Ok(());
            }
            history.push(Message::user(
                "[Willy] Every step of the plan has been done by a sub-agent; their reports are above. \
                 If the project has tests or a build, run them to check the result and fix what is needed. \
                 Then give the user a short summary of what was done."
                    .into(),
            ));
        } else {
            let Some(requirements) = &requirements else { return Ok(()) };
            let gaps = match check(ctx, &goal, requirements, since).await {
                Ok(gaps) => gaps,
                Err(e) if ctx.cancel.is_cancelled() => return Err(e),
                Err(e) => {
                    ctx.emit(None, AgentEvent::Notice { message: format!("Vérification sur preuves impossible : {e:#}") });
                    return Ok(());
                }
            };
            if gaps.is_empty() {
                let n = requirements.len();
                let message = format!("Vérifié sur preuves : {n} exigence{} sur {n}.", plural(n));
                ctx.emit(None, AgentEvent::Notice { message });
                return Ok(());
            }
            if followups == MAX_FOLLOWUPS {
                return unproven(ctx, history, requirements.len(), &gaps);
            }
            followups += 1;
            history.push(Message::user(gaps_note(&gaps)));
        }
        let specs = agent::with_extensions(ctx, tools::specs(true), false);
        // Dernier passage : un plan écrit pendant la vérification reste au modèle.
        let policy = if replans == MAX_REPLANS { PlanPolicy::Keep } else { policy };
        let ep = agent::main_endpoint(ctx);
        let end = agent::agent_loop(ctx, None, history, &specs, &ep, agent::MAIN_MAX_STEPS, policy).await?;
        handoff = end.handoff;
        if !end.added.is_empty() {
            goal = agent::request_of_turn(&goal, &end.added);
            requirements = self::requirements(ctx, &goal).await?;
        }
        if handoff.is_some() {
            replans += 1;
        }
    }
}

/// Les exigences de la demande ; None, et l'utilisateur le sait, si le modèle n'en donne pas de lisibles.
async fn requirements(ctx: &Ctx, goal: &str) -> Result<Option<Vec<String>>> {
    match assess::requirements(ctx, goal).await {
        Ok(r) => Ok(Some(r)),
        Err(e) if ctx.cancel.is_cancelled() => Err(e),
        Err(e) => {
            ctx.emit(None, AgentEvent::Notice { message: format!("Pas de vérification sur preuves : exigences non listées ({e:#}).") });
            Ok(None)
        }
    }
}

/// Les exigences que les sorties d'outils enregistrées après le message `since` ne montrent pas.
async fn check(ctx: &Ctx, goal: &str, requirements: &[String], since: i64) -> Result<Vec<Finding>> {
    let evidence = assess::evidence(&ctx.state.store, &ctx.session_id, since)?;
    let findings = assess::assess(ctx, goal, requirements, &evidence).await?;
    Ok(findings.into_iter().filter(|f| f.status != Status::Satisfied).collect())
}

/// Ce que l'agent principal reçoit quand il manque des preuves.
fn gaps_note(gaps: &[Finding]) -> String {
    let mut text = String::from("[Willy] An independent check compared the result with the request. The tool outputs do not show:\n");
    for g in gaps {
        let why = if g.status == Status::Unmet { "shown as not done" } else { "nothing shows it" };
        let note = if g.note.is_empty() { String::new() } else { format!(": {}", g.note) };
        text.push_str(&format!("- {} ({why}{note})\n", g.requirement));
    }
    text.push_str(
        "Do what is missing, or check it with a tool (run the tests or the program, read the file) so that \
         its output shows it. Then give the user a short summary.",
    );
    text
}

/// Dit à l'utilisateur ce qui reste sans preuve, dans le fil (le message est gardé).
fn unproven(ctx: &Ctx, history: &mut Vec<Message>, total: usize, gaps: &[Finding]) -> Result<()> {
    let mut text = format!("Vérification sur preuves : {} exigence{} sur {total} sans preuve.\n", gaps.len(), plural(gaps.len()));
    for g in gaps {
        let why = if g.status == Status::Unmet { "pas faite" } else { "rien ne le montre" };
        let note = if g.note.is_empty() { String::new() } else { format!(" ({})", g.note) };
        text.push_str(&format!("\n- {} : {why}{note}", g.requirement));
    }
    ctx.emit(None, AgentEvent::TextDelta { text: text.clone() });
    let mut msg = Message::assistant(text);
    msg.db_id = Some(ctx.record(None, &msg, AgentEvent::AssistantEnd)?);
    history.push(msg);
    Ok(())
}

fn plural(n: usize) -> &'static str {
    if n > 1 { "s" } else { "" }
}

fn plan_text(items: &[TodoItem], current: &[usize]) -> String {
    items
        .iter()
        .enumerate()
        .map(|(k, it)| {
            let mark = match it.status.as_str() {
                "completed" => "[x]",
                "skipped" => "[-]",
                _ if current.contains(&k) => "[>]",
                _ => "[ ]",
            };
            let you = if current.contains(&k) { "   <- your step" } else { "" };
            format!("{mark} {}. {}{you}", k + 1, it.content)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn step_prompt(goal: &str, items: &[TodoItem], current: &[usize], k: usize, reports: &[(usize, String)]) -> String {
    let mut p = format!(
        "You are doing one step of a larger plan.\n\nOverall goal, from the user:\n{}\n\nPlan:\n{}\n",
        tools::clip(goal, 3000),
        plan_text(items, current)
    );
    if !reports.is_empty() {
        p.push_str("\nReports from the steps already done:\n");
        for (i, r) in reports.iter().rev().take(6).rev() {
            p.push_str(&format!("- Step {}: {r}\n", i + 1));
        }
    }
    p.push_str(&format!(
        "\nYour step: {}\n\nDo only this step, completely; other steps are done by other agents. \
         When you are done, reply with a short report: what you did, the files you created or changed, \
         and what the next steps need to know. Only if a tool error you could not get around kept you from \
         finishing, start your report with \"FAILED:\" and explain why; if your tool calls succeeded, \
         the step is done.",
        items[k].content
    ));
    p
}

fn save_plan(ctx: &Ctx, items: &[TodoItem]) -> Result<()> {
    ctx.state.store.set_plan(&ctx.session_id, items)?;
    ctx.emit(None, AgentEvent::Plan { items: items.to_vec() });
    Ok(())
}

/// Le rapport d'un sous-agent qui n'a pas pu finir, sans le « FAILED: » que la consigne lui demande
/// (certains modèles le mettent en gras ou en titre) ; `None` si l'étape est faite.
fn failure(report: &str) -> Option<&str> {
    let marks = |c: char| c.is_whitespace() || matches!(c, '*' | '#' | '_' | ':');
    report.trim_start_matches(marks).strip_prefix("FAILED").map(|rest| rest.trim_matches(marks))
}

/// Pourquoi une étape n'est pas finie, en une phrase : le début du rapport, coupé entre deux mots.
fn reason(report: &str) -> String {
    let first =
        report.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#')).unwrap_or("Le sous-agent n'a pas dit pourquoi");
    // Une raison tout entière entre parenthèses s'écrit comme une phrase.
    let inner = first.strip_prefix('(').and_then(|l| l.strip_suffix(')')).filter(|l| !l.contains(['(', ')']));
    let text = inner.unwrap_or(first);
    let mut chars = text.chars();
    let mut line: String = chars.next().into_iter().flat_map(char::to_uppercase).chain(chars).collect();
    if let Some((cut, _)) = line.char_indices().nth(REASON_CHARS) {
        line.truncate(line[..cut].rfind(' ').unwrap_or(cut));
        line.push('…');
    } else if !line.ends_with(['.', '!', '?', '…']) {
        line.push('.');
    }
    line
}

/// Ce que Willy répond quand une étape a échoué deux fois. Le rapport entier est dans le sous-agent.
fn failed_step(k: usize, step: &str, report: &str) -> String {
    format!(
        "En bref : l'étape {} n'est pas terminée, malgré deux essais.\n{}\n\n\
         **Étape {}** : {step}. Son rapport complet est dans la ligne dépliable au-dessus.\n\n\
         Je la réessaie autrement, je la modifie ou je la passe ?",
        k + 1,
        reason(report),
        k + 1,
        step = step.trim_end_matches('.'),
    )
}

/// Une étape, avec une seconde tentative si la première échoue.
async fn run_step(ctx: &Ctx, call: &ToolCall, slot: Option<u32>) -> Result<String> {
    let mut call = call.clone();
    let mut last_error = String::new();
    for attempt in 0..2 {
        if attempt == 1 {
            let mut args: serde_json::Value = serde_json::from_str(&call.arguments)?;
            let prompt = args["prompt"].as_str().unwrap_or_default().to_string();
            args["prompt"] = json!(format!(
                "{prompt}\n\nA first attempt at this step failed: {}\nDo not repeat what made it fail.",
                tools::clip(&last_error, REPORT_CHARS)
            ));
            call.arguments = args.to_string();
        }
        match agent::run_tool(ctx, None, &call, slot, PlanPolicy::Keep).await.map(|o| o.text) {
            Ok(report) => match failure(&report) {
                None => return Ok(report),
                Some(why) => last_error = why.to_string(),
            },
            Err(e) if ctx.cancel.is_cancelled() => return Err(e),
            Err(e) => last_error = format!("{e:#}"),
        }
    }
    Err(anyhow!("{last_error}"))
}

/// Exécute le plan. Renvoie false si une étape a échoué deux fois (Willy s'arrête et demande).
async fn run(ctx: &Ctx, history: &mut Vec<Message>, mut items: Vec<TodoItem>, goal: &str) -> Result<bool> {
    let (pinned, free_slots, parallel) = agent::sub_slots(ctx);
    ctx.emit(
        None,
        AgentEvent::Notice {
            message: format!(
                "Willy exécute le plan : un sous-agent par étape, avec un contexte neuf{}.",
                if parallel > 1 { format!(", jusqu'à {parallel} en parallèle pour les étapes indépendantes") } else { String::new() }
            ),
        },
    );
    for it in items.iter_mut() {
        if it.status == "in_progress" {
            it.status = "pending".into();
        }
    }
    save_plan(ctx, &items)?;
    let mut reports: Vec<(usize, String)> = Vec::new();
    let mut i = 0;
    while i < items.len() {
        if items[i].status != "pending" {
            i += 1;
            continue;
        }
        // L'étape i, et les suivantes marquées indépendantes, dans la limite des slots.
        let mut j = i + 1;
        while j < items.len() && items[j].independent && items[j].status == "pending" && j - i < parallel {
            j += 1;
        }
        let skipped = ctx.state.session(&ctx.session_id, |s| s.skipped.clone());
        let group: Vec<usize> = (i..j).filter(|k| !skipped.contains(k)).collect();
        for (k, item) in items.iter_mut().enumerate().take(j).skip(i) {
            item.status = if skipped.contains(&k) { "skipped".into() } else { "in_progress".into() };
        }
        save_plan(ctx, &items)?;
        if group.is_empty() {
            i = j;
            continue;
        }

        let calls: Vec<ToolCall> = group
            .iter()
            .map(|&k| ToolCall {
                id: format!("step_{}", uuid::Uuid::new_v4().simple()),
                name: "task".into(),
                arguments: json!({
                    "description": format!("Étape {} : {}", k + 1, tools::clip(&items[k].content, 80)),
                    "prompt": step_prompt(goal, &items, &group, k, &reports),
                    "mode": "edit",
                })
                .to_string(),
            })
            .collect();
        let mut assistant = Message { role: "assistant".into(), tool_calls: calls.clone(), ..Default::default() };
        assistant.db_id = Some(ctx.record(None, &assistant, AgentEvent::AssistantEnd)?);
        history.push(assistant);
        for c in &calls {
            ctx.emit(None, AgentEvent::ToolCall { id: c.id.clone(), name: c.name.clone(), arguments: c.arguments.clone() });
        }

        let results = futures_util::future::join_all(calls.iter().enumerate().map(|(n, call)| {
            let slot = pinned.then(|| 1 + (n as u32) % free_slots);
            run_step(ctx, call, slot)
        }))
        .await;

        let mut failed: Option<(usize, String)> = None;
        for ((&k, call), result) in group.iter().zip(&calls).zip(results) {
            let (out, is_error) = match result {
                Ok(report) => {
                    items[k].status = "completed".into();
                    reports.push((k, tools::clip(&report, REPORT_CHARS)));
                    (report, false)
                }
                Err(e) if ctx.cancel.is_cancelled() => return Err(e),
                Err(e) => {
                    items[k].status = "pending".into();
                    failed.get_or_insert((k, format!("{e:#}")));
                    (format!("Erreur : {e:#}"), true)
                }
            };
            let out = tools::clip(&out, 24_000);
            let mut msg = Message::tool_result(&call.id, &call.name, out.clone(), is_error);
            let event = AgentEvent::ToolResult { id: call.id.clone(), content: out, is_error, images: vec![] };
            msg.db_id = Some(ctx.record(None, &msg, event)?);
            history.push(msg);
        }
        save_plan(ctx, &items)?;

        if let Some((k, error)) = failed {
            let text = failed_step(k, &items[k].content, &error);
            ctx.emit(None, AgentEvent::TextDelta { text: text.clone() });
            let mut msg = Message::assistant(text);
            msg.db_id = Some(ctx.record(None, &msg, AgentEvent::AssistantEnd)?);
            history.push(msg);
            return Ok(false);
        }
        i = j;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_llm::{MockLlm, Reply};
    use crate::state::AppState;
    use crate::store::Store;
    use serde_json::Value;
    use std::sync::{Arc, Mutex};
    use tokio_util::sync::CancellationToken;

    fn system(req: &Value) -> String {
        req["messages"][0]["content"].as_str().unwrap_or("").to_string()
    }
    fn first_user(req: &Value) -> String {
        req["messages"][1]["content"].as_str().unwrap_or("").to_string()
    }
    fn has_tool_results(req: &Value) -> bool {
        req["messages"].as_array().unwrap().iter().any(|m| m["role"] == "tool")
    }
    fn last_text(req: &Value) -> String {
        req["messages"].as_array().unwrap().last().map(|m| m["content"].as_str().unwrap_or("").to_string()).unwrap_or_default()
    }

    fn plan(n: usize) -> Reply {
        let todos: Vec<Value> =
            (1..=n).map(|k| json!({"content": format!("Étape numéro {k}"), "status": "pending", "independent": k == 3})).collect();
        Reply::call("todo_write", json!({ "todos": todos }))
    }

    struct Run {
        state: Arc<AppState>,
        session: String,
        mock: MockLlm,
        dir: std::path::PathBuf,
        events: Vec<EventEnvelope>,
    }

    fn is_requirements(req: &Value) -> bool {
        system(req).starts_with("You read a task request")
    }
    fn is_assessment(req: &Value) -> bool {
        system(req).starts_with("You check whether a task was really done")
    }

    /// Sans vérification sur preuves : la liste des exigences est illisible, Willy s'en passe.
    async fn run(script: impl Fn(&Value, usize) -> Reply + Send + Sync + 'static, slash_plan: bool) -> Run {
        run_checked(move |req, n| if is_requirements(req) { Reply::text("pas de liste") } else { script(req, n) }, slash_plan).await
    }

    /// Le script répond aussi à la liste des exigences et à l'examinateur.
    async fn run_checked(script: impl Fn(&Value, usize) -> Reply + Send + Sync + 'static, slash_plan: bool) -> Run {
        run_linked(script, slash_plan, Arc::default()).await
    }

    /// `link` donne au script la session en cours : de quoi y écrire pendant le tour.
    async fn run_linked(
        script: impl Fn(&Value, usize) -> Reply + Send + Sync + 'static,
        slash_plan: bool,
        link: Arc<std::sync::OnceLock<(Arc<AppState>, String)>>,
    ) -> Run {
        let mock = MockLlm::start(script).await;
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("test.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let session = store.create_session(&project.id).unwrap();
        let mut settings = Settings::single("openai", &mock.url, "mock", 32768);
        settings.servers[0].slots = 3;
        settings.parallel_agents = 2;
        settings.pin_slots = true;
        store.save_settings(&settings).unwrap();
        let state = Arc::new(AppState::new(store, dir.clone()));
        link.set((state.clone(), session.id.clone())).ok();
        let events: Arc<Mutex<Vec<EventEnvelope>>> = Arc::default();
        let sink = events.clone();
        let ctx = Ctx {
            emitter: Arc::new(move |e| sink.lock().unwrap().push(e)),
            state: state.clone(),
            session_id: session.id.clone(),
            bot: crate::bots::ZABRICO.into(),
            writes: true,
            root: dir.clone(),
            settings,
            cancel: CancellationToken::new(),
        };
        if slash_plan {
            agent::run_plan(ctx, "Fais la grosse tâche.".into()).await;
        } else {
            agent::run_turn(ctx, "Fais la grosse tâche.".into(), vec![]).await;
        }
        let events = std::mem::take(&mut *events.lock().unwrap());
        for e in &events {
            if let AgentEvent::Error { message } = &e.event {
                println!("erreur : {message}");
            }
        }
        Run { state, session: session.id, mock, dir, events }
    }

    fn notices(r: &Run) -> Vec<String> {
        r.events
            .iter()
            .filter_map(|e| match &e.event {
                AgentEvent::Notice { message } => Some(message.clone()),
                _ => None,
            })
            .collect()
    }

    fn sub_requests(r: &Run) -> Vec<Value> {
        r.mock.requests.lock().unwrap().iter().filter(|q| system(q).starts_with("You are a sub-agent")).cloned().collect()
    }

    fn final_answer(r: &Run) -> String {
        let msgs = r.state.store.all_messages(&r.session).unwrap();
        msgs.iter()
            .rev()
            .find(|m| m.parent.is_none() && m.message.role == "assistant" && !m.message.content.is_empty())
            .map(|m| m.message.content.clone())
            .unwrap_or_default()
    }

    #[tokio::test]
    async fn long_plan_is_run_step_by_step_with_fresh_sub_agents() {
        let r = run(
            |req, _| {
                let sys = system(req);
                if sys.starts_with("You are a sub-agent") {
                    let step = first_user(req);
                    let n = step.split("Your step: Étape numéro ").nth(1).and_then(|x| x.chars().next()).unwrap_or('?');
                    return Reply::text(&format!("Rapport de l'étape {n} : fait."));
                }
                if last_text(req).contains("Every step of the plan has been done") {
                    return Reply::text("Tout est fait.");
                }
                if !has_tool_results(req) { plan(4) } else { Reply::text("ne devrait pas arriver") }
            },
            false,
        )
        .await;
        let subs = sub_requests(&r);
        assert_eq!(subs.len(), 4, "un sous-agent par étape");
        // Contexte neuf : le sous-agent ne voit que son prompt, avec les rapports précédents.
        assert_eq!(subs[3]["messages"].as_array().unwrap().len(), 2);
        assert!(first_user(&subs[3]).contains("Rapport de l'étape 2"));
        // Étapes 2 et 3 (la 3 est indépendante) en parallèle, chacune sur son slot.
        let slots: Vec<i64> = subs.iter().map(|q| q["id_slot"].as_i64().unwrap()).collect();
        assert!(slots.iter().all(|s| *s >= 1), "sous-agent sur le slot de l'agent principal : {slots:?}");
        assert!(slots.contains(&2), "les étapes indépendantes ne sont pas parties ensemble : {slots:?}");
        let plan = r.state.store.plan(&r.session).unwrap();
        assert!(plan.iter().all(|i| i.status == "completed"), "{plan:?}");
        assert_eq!(final_answer(&r), "Tout est fait.");
        std::fs::remove_dir_all(&r.dir).ok();
    }

    fn verifications(req: &Value) -> usize {
        req["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["content"].as_str().unwrap_or("").contains("Every step of the plan has been done"))
            .count()
    }

    /// Le modèle écrit un nouveau plan pendant la vérification : il est exécuté, le tour ne s'arrête pas là.
    #[tokio::test]
    async fn a_plan_written_during_the_check_is_run_too() {
        let r = run(
            |req, _| {
                if system(req).starts_with("You are a sub-agent") {
                    return Reply::text("fait");
                }
                match verifications(req) {
                    0 if !has_tool_results(req) => plan(4),
                    1 if last_text(req).contains("Every step of the plan has been done") => plan(5),
                    2 => Reply::text("Tout est fait."),
                    _ => Reply::text("ne devrait pas arriver"),
                }
            },
            false,
        )
        .await;
        assert_eq!(sub_requests(&r).len(), 9, "les deux plans doivent être exécutés");
        let plan = r.state.store.plan(&r.session).unwrap();
        assert!(plan.len() == 5 && plan.iter().all(|i| i.status == "completed"), "{plan:?}");
        assert_eq!(final_answer(&r), "Tout est fait.");
        std::fs::remove_dir_all(&r.dir).ok();
    }

    /// Un modèle qui replanifie sans fin : après `MAX_REPLANS`, le plan lui reste et il conclut.
    #[tokio::test]
    async fn replanning_is_bounded() {
        let r = run(
            |req, _| {
                if system(req).starts_with("You are a sub-agent") {
                    return Reply::text("fait");
                }
                if last_text(req).contains("Plan mis à jour") {
                    return Reply::text("Je termine moi-même.");
                }
                plan(4)
            },
            false,
        )
        .await;
        assert_eq!(sub_requests(&r).len(), 4 * (1 + MAX_REPLANS));
        assert_eq!(final_answer(&r), "Je termine moi-même.");
        std::fs::remove_dir_all(&r.dir).ok();
    }

    /// Un sous-agent qui regarde le dossier : sa sortie d'outil sert de preuve.
    fn looking_sub_agent(req: &Value) -> Reply {
        if has_tool_results(req) { Reply::text("fait") } else { Reply::call("list_dir", json!({"path": "."})) }
    }

    /// Agent principal : un plan de 4 étapes, puis « Tout est fait. » à chaque fin de travail.
    fn main_agent(req: &Value) -> Reply {
        if !has_tool_results(req) { plan(4) } else { Reply::text("Tout est fait.") }
    }

    fn assessments(r: &Run) -> Vec<Value> {
        r.mock.requests.lock().unwrap().iter().filter(|q| is_assessment(q)).cloned().collect()
    }

    fn sent_back(r: &Run) -> usize {
        let reqs = r.mock.requests.lock().unwrap();
        reqs.iter().filter(|q| last_text(q).contains("An independent check")).count()
    }

    #[tokio::test]
    async fn a_result_shown_by_tool_outputs_is_announced_as_proven() {
        let r = run_checked(
            |req, _| {
                if is_requirements(req) {
                    return Reply::text("{\"requirements\": [\"Le dossier est listé\", \"Le résumé est donné\"]}");
                }
                if is_assessment(req) {
                    return Reply::text(
                        "{\"verdicts\": [{\"requirement\": 1, \"status\": \"satisfied\", \"evidence\": [\"E1\"]}, \
                         {\"requirement\": 2, \"status\": \"satisfied\", \"evidence\": [\"E4\"]}]}",
                    );
                }
                if system(req).starts_with("You are a sub-agent") {
                    return looking_sub_agent(req);
                }
                main_agent(req)
            },
            false,
        )
        .await;
        let a = assessments(&r);
        assert_eq!(a.len(), 1);
        let shown = first_user(&a[0]);
        // Les sorties d'outils des sous-agents sont des preuves ; leurs rapports n'en sont pas.
        assert!(shown.contains("[E4] list_dir .") && !shown.contains("[E5]"), "{shown}");
        assert!(!shown.contains("fait"), "un rapport de sous-agent est donné comme preuve : {shown}");
        assert_eq!(sent_back(&r), 0);
        assert!(notices(&r).contains(&"Vérifié sur preuves : 2 exigences sur 2.".to_string()), "{:?}", notices(&r));
        assert_eq!(final_answer(&r), "Tout est fait.");
        std::fs::remove_dir_all(&r.dir).ok();
    }

    /// Sans preuve, l'agent principal est renvoyé au travail une fois, puis l'utilisateur est prévenu.
    #[tokio::test]
    async fn what_stays_unproven_sends_the_agent_back_then_is_told() {
        let r = run_checked(
            |req, _| {
                if is_requirements(req) {
                    return Reply::text("{\"requirements\": [\"Les tests passent\"]}");
                }
                if is_assessment(req) {
                    return Reply::text("{\"verdicts\": [{\"requirement\": 1, \"status\": \"unknown\", \"note\": \"aucun test lancé\"}]}");
                }
                if system(req).starts_with("You are a sub-agent") {
                    return Reply::text("fait");
                }
                main_agent(req)
            },
            false,
        )
        .await;
        assert_eq!(assessments(&r).len(), 1 + MAX_FOLLOWUPS);
        assert_eq!(sent_back(&r), MAX_FOLLOWUPS);
        let note = r.mock.requests.lock().unwrap().iter().map(last_text).find(|t| t.contains("An independent check")).unwrap();
        assert!(note.contains("Les tests passent (nothing shows it: aucun test lancé)"), "{note}");
        let answer = final_answer(&r);
        assert!(answer.contains("1 exigence sur 1 sans preuve") && answer.contains("Les tests passent : rien ne le montre"), "{answer}");
        std::fs::remove_dir_all(&r.dir).ok();
    }

    /// Ce que l'utilisateur ajoute pendant que le plan s'exécute compte dans ce qui est vérifié.
    #[tokio::test]
    async fn what_the_user_adds_during_the_plan_is_checked_too() {
        let link: Arc<std::sync::OnceLock<(Arc<AppState>, String)>> = Arc::default();
        let (seen, written) = (link.clone(), std::sync::Once::new());
        let r = run_linked(
            move |req, _| {
                if is_requirements(req) {
                    return Reply::text("{\"requirements\": [\"Le dossier est listé\"]}");
                }
                if is_assessment(req) {
                    return Reply::text("{\"verdicts\": [{\"requirement\": 1, \"status\": \"satisfied\", \"evidence\": [\"E1\"]}]}");
                }
                if system(req).starts_with("You are a sub-agent") {
                    written.call_once(|| {
                        let (state, id) = seen.get().unwrap();
                        state.session(id, |s| s.queued = Some("Et en français.".into()));
                    });
                    return looking_sub_agent(req);
                }
                main_agent(req)
            },
            false,
            link,
        )
        .await;
        let listed: Vec<bool> = r
            .mock
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|q| is_requirements(q))
            .map(|q| last_text(q).contains("Et en français."))
            .collect();
        assert_eq!(listed, [false, true]);
        assert!(first_user(&assessments(&r)[0]).contains("Et en français."));
        std::fs::remove_dir_all(&r.dir).ok();
    }

    /// Un verdict qui cite une preuve inexistante est redemandé, pas cru.
    #[tokio::test]
    async fn a_verdict_citing_missing_evidence_is_asked_again() {
        let r = run_checked(
            |req, _| {
                if is_requirements(req) {
                    return Reply::text("{\"requirements\": [\"Le dossier est listé\"]}");
                }
                if is_assessment(req) {
                    let cited = if req["messages"].as_array().unwrap().len() > 2 { "E1" } else { "E99" };
                    return Reply::text(&format!(
                        "{{\"verdicts\": [{{\"requirement\": 1, \"status\": \"satisfied\", \"evidence\": [\"{cited}\"]}}]}}"
                    ));
                }
                if system(req).starts_with("You are a sub-agent") {
                    return looking_sub_agent(req);
                }
                main_agent(req)
            },
            false,
        )
        .await;
        let a = assessments(&r);
        assert_eq!(a.len(), 2);
        assert!(last_text(&a[1]).contains("E99, which is not an observation id"), "{}", last_text(&a[1]));
        assert!(notices(&r).contains(&"Vérifié sur preuves : 1 exigence sur 1.".to_string()), "{:?}", notices(&r));
        std::fs::remove_dir_all(&r.dir).ok();
    }

    #[tokio::test]
    async fn a_step_failing_twice_stops_and_asks_the_user() {
        let r = run(
            |req, _| {
                let sys = system(req);
                if sys.starts_with("You are a sub-agent") {
                    return if first_user(req).contains("Your step: Étape numéro 2") {
                        Reply::text("FAILED: le fichier est introuvable")
                    } else {
                        Reply::text("fait")
                    };
                }
                if !has_tool_results(req) { plan(4) } else { Reply::text("Tout est fait.") }
            },
            false,
        )
        .await;
        let subs = sub_requests(&r);
        let step2 = subs.iter().filter(|q| first_user(q).contains("Your step: Étape numéro 2")).count();
        assert_eq!(step2, 2, "l'étape 2 doit être tentée deux fois");
        assert!(!subs.iter().any(|q| first_user(q).contains("Your step: Étape numéro 4")), "l'étape 4 a été lancée après l'échec");
        let answer = final_answer(&r);
        assert!(answer.starts_with("En bref : l'étape 2 n'est pas terminée") && answer.contains("Le fichier est introuvable."), "{answer}");
        assert_eq!(r.state.store.plan(&r.session).unwrap()[1].status, "pending");
        std::fs::remove_dir_all(&r.dir).ok();
    }

    /// L'échec d'une étape se lit comme une réponse : ni « FAILED », ni rapport collé et coupé en plein mot.
    #[test]
    fn a_failed_step_reads_like_an_answer() {
        let report = "FAILED: (partiellement — la série `polish.js` n'a pas pu être exécutée)\n\n## Ce que j'ai fait\n\nTout relancé.";
        let why = failure(report).unwrap();
        assert_eq!(reason(why), "Partiellement — la série `polish.js` n'a pas pu être exécutée.");
        let answer = failed_step(3, "Corriger les écarts", why);
        assert!(answer.contains("l'étape 4") && !answer.contains("FAILED") && !answer.contains("Tout relancé"), "{answer}");
        assert_eq!(failure("**FAILED:** port occupé"), Some("port occupé"));
        assert_eq!(failure("Fait, 0 FAILED."), None);
        assert_eq!(reason("## Bilan\n\nPort occupé (8080)"), "Port occupé (8080).");
        assert_eq!(reason(""), "Le sous-agent n'a pas dit pourquoi.");
        let long = reason(&"mot ".repeat(200));
        assert!(long.ends_with("mot…") && long.chars().count() <= REASON_CHARS + 1, "{long}");
    }

    #[tokio::test]
    async fn slash_plan_runs_even_a_short_plan_and_the_planner_only_reads() {
        let r = run(
            |req, _| {
                let sys = system(req);
                if sys.starts_with("You are a sub-agent") {
                    return Reply::text("fait");
                }
                if last_text(req).contains("Every step of the plan has been done") {
                    return Reply::text("Terminé.");
                }
                if !has_tool_results(req) { plan(2) } else { Reply::text("??") }
            },
            true,
        )
        .await;
        let reqs = r.mock.requests.lock().unwrap().clone();
        let planner_tools: Vec<String> =
            reqs[0]["tools"].as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect();
        assert!(
            planner_tools.contains(&"todo_write".to_string()) && !planner_tools.contains(&"write_file".to_string()),
            "{planner_tools:?}"
        );
        assert!(last_text(&reqs[0]).contains("Plan this task"));
        assert_eq!(sub_requests(&r).len(), 2);
        assert_eq!(final_answer(&r), "Terminé.");
        // La consigne de planification n'est pas enregistrée dans la session.
        let first = &r.state.store.all_messages(&r.session).unwrap()[0];
        assert_eq!(first.message.content, "Fais la grosse tâche.");
        std::fs::remove_dir_all(&r.dir).ok();
    }

    /// Avec un vrai serveur (variables WILLY_TEST_*) : /plan, sous-agents sur leurs slots,
    /// titre de session par le modèle.
    #[tokio::test]
    #[ignore]
    async fn slash_plan_against_local_server() {
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("test.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let session = store.create_session(&project.id).unwrap();
        let mut settings = crate::types::test_settings();
        settings.servers[0].slots = 2;
        settings.pin_slots = true;
        settings.roles.title.model = settings.roles.main.model.clone();
        store.save_settings(&settings).unwrap();
        let state = Arc::new(AppState::new(store, dir.clone()));
        let events: Arc<Mutex<Vec<EventEnvelope>>> = Arc::default();
        let sink = events.clone();
        let ctx = Ctx {
            emitter: Arc::new(move |e| sink.lock().unwrap().push(e)),
            state: state.clone(),
            session_id: session.id.clone(),
            bot: crate::bots::ZABRICO.into(),
            writes: true,
            root: dir.clone(),
            settings,
            cancel: CancellationToken::new(),
        };
        let started = std::time::Instant::now();
        agent::run_plan(
            ctx,
            "Create three text files: one.txt containing the word un, two.txt containing deux, three.txt containing trois.".into(),
        )
        .await;
        println!("--- durée : {:.1} s", started.elapsed().as_secs_f32());
        for e in events.lock().unwrap().iter() {
            match &e.event {
                AgentEvent::Error { message } => println!("ERREUR : {message}"),
                AgentEvent::Notice { message } => println!("note : {message}"),
                AgentEvent::Title { title } => println!("titre : {title}"),
                _ => {}
            }
        }
        let plan = state.store.plan(&session.id).unwrap();
        for i in &plan {
            println!("[{}] {}", i.status, i.content);
        }
        for m in state.store.all_messages(&session.id).unwrap() {
            let calls: Vec<String> = m.message.tool_calls.iter().map(|c| c.name.clone()).collect();
            let text: String = m.message.content.chars().take(160).collect();
            println!("{:?} {} {:?} {}", m.parent, m.message.role, calls, text.replace('\n', " / "));
        }
        for f in ["one.txt", "two.txt", "three.txt"] {
            println!("{f} : {:?}", std::fs::read_to_string(dir.join(f)).ok());
        }
        assert!(!plan.is_empty(), "le modèle n'a pas écrit de plan");
        std::fs::remove_dir_all(&dir).ok();
    }
}
