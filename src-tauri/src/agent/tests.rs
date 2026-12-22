use super::*;
use crate::store::Store;
use std::sync::Mutex;

/// Un tour complet contre un serveur Ollama local : `cargo test -- --ignored`
#[tokio::test]
#[ignore]
async fn full_turn_reads_a_file() {
    let dir = crate::testing::temp_dir();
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
        bot: crate::bots::ZABRICO.into(),
        writes: true,
        root: dir.clone(),
        settings,
        cancel: CancellationToken::new(),
    };
    run_turn(ctx, "Read notes.txt with the read_file tool and tell me the secret word.".into(), vec![]).await;

    let msgs = state.store.all_messages(&session.id).unwrap();
    for m in &msgs {
        println!(
            "{:?} {} {:?} {}",
            m.parent,
            m.message.role,
            m.message.tool_calls.iter().map(|t| &t.name).collect::<Vec<_>>(),
            m.message.content.chars().take(120).collect::<String>()
        );
    }
    let evs = events.lock().unwrap();
    assert!(matches!(evs.first().map(|e| &e.event), Some(AgentEvent::TurnStart)));
    assert!(matches!(evs.last().map(|e| &e.event), Some(AgentEvent::TurnEnd { outcome: Outcome::Done, next: false })));
    assert!(msgs.iter().any(|m| m.message.tool_calls.iter().any(|t| t.name == "read_file")), "read_file jamais appelé");
    let last = msgs.last().unwrap();
    assert_eq!(last.message.role, "assistant");
    assert!(last.message.content.to_lowercase().contains("pamplemousse"), "réponse finale : {}", last.message.content);
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
#[ignore]
async fn sub_agent_reports_back() {
    let dir = crate::testing::temp_dir();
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
        bot: crate::bots::ZABRICO.into(),
        writes: true,
        root: dir.clone(),
        settings,
        cancel: CancellationToken::new(),
    };
    run_turn(ctx, "Use the task tool to start a sub-agent whose prompt is: 'Read docs/a.md and report the colour it mentions.' Then tell me the colour.".into(), vec![]).await;
    let msgs = state.store.all_messages(&session.id).unwrap();
    for m in &msgs {
        println!(
            "{:?} {} {:?} {}",
            m.parent.as_deref().map(|p| &p[..8.min(p.len())]),
            m.message.role,
            m.message.tool_calls.iter().map(|t| &t.name).collect::<Vec<_>>(),
            m.message.content.chars().take(100).collect::<String>().replace('\n', " ")
        );
    }
    assert!(msgs.iter().any(|m| m.parent.is_some()), "aucun message de sous-agent");
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
#[ignore]
async fn compaction_keeps_full_log_but_shortens_model_history() {
    let dir = crate::testing::temp_dir();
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
        bot: crate::bots::ZABRICO.into(),
        writes: true,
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

use crate::mock_llm::{MockLlm, Reply, is_summary_request};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Run {
    state: Arc<AppState>,
    session: String,
    events: Arc<Mutex<Vec<EventEnvelope>>>,
    dir: PathBuf,
}

/// Le contexte d'un nouveau tour dans la session de `run`.
fn ctx_of(run: &Run) -> Ctx {
    let sink = run.events.clone();
    Ctx {
        emitter: Arc::new(move |e| sink.lock().unwrap().push(e)),
        state: run.state.clone(),
        session_id: run.session.clone(),
        bot: crate::bots::ZABRICO.into(),
        writes: true,
        root: run.dir.clone(),
        settings: run.state.store.settings().unwrap(),
        cancel: CancellationToken::new(),
    }
}

/// Une session dont le projet contient un gros fichier, et un tour exécuté contre `mock`.
async fn run_against(mock: &MockLlm, window: u32, prompt: &str) -> Run {
    let dir = crate::testing::temp_dir();
    run_in(dir, mock, window, prompt).await
}

/// Pareil, dans un dossier de projet déjà préparé.
async fn run_in(dir: PathBuf, mock: &MockLlm, window: u32, prompt: &str) -> Run {
    run_with(dir, mock, window, prompt, vec![]).await
}

/// Comme `run_in`, avec des pièces jointes.
async fn run_with(dir: PathBuf, mock: &MockLlm, window: u32, prompt: &str, attachments: Vec<String>) -> Run {
    run_on(dir, Settings::single("openai", &mock.url, "mock", window), prompt, attachments).await
}

async fn run_on(dir: PathBuf, settings: Settings, prompt: &str, attachments: Vec<String>) -> Run {
    let big: String = (0..4000).map(|i| format!("ligne {i:05} : du contenu de remplissage pour le test\n")).collect();
    std::fs::write(dir.join("big.txt"), big).unwrap();
    let store = Store::open(&dir.join("test.db")).unwrap();
    let project = store.add_project(dir.to_str().unwrap()).unwrap();
    store.trust_connectors(&project.id, true).unwrap();
    let session = store.create_session(&project.id).unwrap();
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
    run_turn(ctx, prompt.into(), attachments).await;
    Run { state, session: session.id, events, dir }
}

/// Un modèle qui ne sait pas appeler d'outils n'en reçoit pas, et le sait ; ce qu'il consomme se compte.
#[tokio::test]
async fn a_model_without_tools_only_talks_and_its_tokens_are_counted() {
    let mock = MockLlm::start(|_, _| Reply::text("{\"name\": \"read_file\", \"arguments\": {\"path\": \"big.txt\"}}")).await;
    let dir = crate::testing::temp_dir();
    let mut settings = Settings::single("openai", &mock.url, "mock", 32768);
    settings.roles.main.tools = Some(false);
    let run = run_on(dir, settings, "Lis big.txt", vec![]).await;
    let requests = mock.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 1, "un appel écrit dans le texte n'est pas exécuté");
    assert!(requests[0].get("tools").is_none() && requests[0].get("parallel_tool_calls").is_none());
    assert!(requests[0]["messages"][0]["content"].as_str().unwrap().contains("cannot call tools"));
    let spent = run.state.store.spent(&run.session).unwrap();
    assert_eq!((spent.len(), spent[0].bot.as_str(), spent[0].server.as_str()), (1, crate::bots::ZABRICO, "main"));
    assert!(spent[0].read > 0);
    assert!(run.events.lock().unwrap().iter().any(|e| matches!(&e.event, AgentEvent::Spent { spent: s } if *s == spent)));
    std::fs::remove_dir_all(&run.dir).ok();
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
    let errors: Vec<_> = evs
        .iter()
        .filter_map(|e| match &e.event {
            AgentEvent::Error { message } => Some(message.clone()),
            _ => None,
        })
        .collect();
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
    evs.iter()
        .filter_map(|e| match &e.event {
            AgentEvent::Notice { message } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

fn last_user_text(req: &Value) -> String {
    let msgs = req["messages"].as_array().unwrap();
    msgs.iter().rev().find(|m| m["role"] == "user").and_then(|m| m["content"].as_str()).unwrap_or("").to_string()
}

#[tokio::test]
async fn looping_text_is_cut_and_the_model_resumes() {
    let mock =
        MockLlm::start(
            |_req, n| {
                if n == 0 { Reply::text(&format!("Voici l'article.\n\n{}", LOOPING.repeat(30))) } else { Reply::text("Fini.") }
            },
        )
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
    let mock =
        MockLlm::start(|_req, n| if n == 0 { Reply { reasoning: LOOPING.repeat(30), ..Default::default() } } else { Reply::text("Fini.") })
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
    {
        let evs = run.events.lock().unwrap();
        assert!(evs.iter().any(|e| matches!(e.event, AgentEvent::ClearText)));
        assert!(!evs.iter().any(|e| matches!(e.event, AgentEvent::Error { .. })));
    }
    std::fs::remove_dir_all(&run.dir).ok();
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
        let tool_results: Vec<String> = req["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["role"] == "tool")
            .map(|m| m["content"].as_str().unwrap_or("").to_string())
            .collect();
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
    let dir = crate::testing::temp_dir();
    std::fs::write(dir.join("other.py"), "if True:\n        x = 1\n").unwrap();
    let store = Store::open(&dir.join("test.db")).unwrap();
    let project = store.add_project(dir.to_str().unwrap()).unwrap();
    let session = store.create_session(&project.id).unwrap();
    let settings = Settings::single("openai", &mock.url, "mock", 32768);
    store.save_settings(&settings).unwrap();
    let state = Arc::new(AppState::new(store, dir.clone()));
    let ctx = Ctx {
        emitter: Arc::new(|_| {}),
        state: state.clone(),
        session_id: session.id.clone(),
        bot: crate::bots::ZABRICO.into(),
        writes: true,
        root: dir.clone(),
        settings,
        cancel: CancellationToken::new(),
    };
    run_turn(ctx, "Modifie les fichiers.".into(), vec![]).await;

    let results: Vec<(bool, String)> = state
        .store
        .all_messages(&session.id)
        .unwrap()
        .into_iter()
        .filter(|m| m.message.role == "tool")
        .map(|m| (m.message.is_error == Some(true), m.message.content))
        .collect();
    for r in &results {
        println!("{r:?}");
    }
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
        if has_tool_result {
            Reply::text("Fini.")
        } else {
            Reply::call("task", serde_json::json!({"description": "voir", "prompt": "Regarde big.txt", "mode": "research"}))
        }
    };
    let mock = MockLlm::start(script).await;
    let dir = crate::testing::temp_dir();
    let store = Store::open(&dir.join("test.db")).unwrap();
    let project = store.add_project(dir.to_str().unwrap()).unwrap();
    store.trust_connectors(&project.id, true).unwrap();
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
    run_turn(ctx, "Regarde big.txt".into(), vec![]).await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;

    let reqs = mock.requests.lock().unwrap().clone();
    let by = |prefix: &str| {
        reqs.iter().filter(|r| r["messages"][0]["content"].as_str().unwrap_or("").starts_with(prefix)).cloned().collect::<Vec<_>>()
    };
    let main = by("You are Zabrico");
    let sub = by("You are a sub-agent");
    let title = by("Write a short title");
    assert!(main.iter().all(|r| r["id_slot"] == 0), "agent principal hors du slot 0");
    assert!(!sub.is_empty() && sub.iter().all(|r| r["id_slot"] == 1), "sous-agent hors du slot 1");
    let sub_tools: Vec<&str> = sub[0]["tools"].as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap()).collect();
    assert!(
        !sub_tools.contains(&"write_file") && !sub_tools.contains(&"bash"),
        "sous-agent de recherche avec outils d'écriture : {sub_tools:?}"
    );
    assert_eq!(title.len(), 1);
    assert_eq!(title[0]["model"], "petit");
    assert_eq!(title[0]["chat_template_kwargs"]["enable_thinking"], false);
    assert_eq!(state.store.session(&session.id).unwrap().title, "Lecture du fichier big");
    assert!(events.lock().unwrap().iter().any(|e| matches!(e.event, AgentEvent::Stats { .. })));
    std::fs::remove_dir_all(&dir).ok();
}

/// Un modèle qui lit les images : une image jointe part avec le message, et `read_file` sur une
/// capture la lui envoie avec la requête suivante, dans un message placé après le résultat de
/// l'outil ; le fil la garde.
#[tokio::test]
async fn a_model_that_reads_images_gets_the_picture_it_opens() {
    let script = |req: &Value, _n: usize| -> Reply {
        match req["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "tool").count() {
            0 => Reply::call("read_file", serde_json::json!({"path": "shot.png"})),
            _ => Reply::text("Un pixel."),
        }
    };
    let mock = MockLlm::start(script).await;
    let dir = crate::testing::temp_dir();
    use base64::Engine;
    std::fs::write(dir.join("shot.png"), base64::engine::general_purpose::STANDARD.decode(crate::images::PIXEL).unwrap()).unwrap();
    let store = Store::open(&dir.join("test.db")).unwrap();
    let project = store.add_project(dir.to_str().unwrap()).unwrap();
    let session = store.create_session(&project.id).unwrap();
    let mut settings = Settings::single("openai", &mock.url, "mock", 32768);
    settings.roles.main.images = "on".into();
    store.save_settings(&settings).unwrap();
    let state = Arc::new(AppState::new(store, dir.clone()));
    let ctx = Ctx {
        emitter: Arc::new(|_| {}),
        state: state.clone(),
        session_id: session.id.clone(),
        bot: crate::bots::ZABRICO.into(),
        writes: true,
        root: dir.clone(),
        settings,
        cancel: CancellationToken::new(),
    };
    run_turn(ctx, "Que montre shot.png ?".into(), vec!["shot.png".into()]).await;

    let reqs = mock.requests.lock().unwrap().clone();
    assert!(reqs[0]["messages"][0]["content"].as_str().unwrap().contains("You can see images"));
    // L'image jointe au message part avec lui, sans passer par un outil.
    let asked = &reqs[0]["messages"][1]["content"];
    assert!(asked[0]["text"].as_str().unwrap().contains("<image path=\"shot.png\" />"), "{asked}");
    assert_eq!(asked[1]["image_url"]["url"], format!("data:image/png;base64,{}", crate::images::PIXEL));
    let sent = reqs[1]["messages"].as_array().unwrap();
    let tool = sent.iter().position(|m| m["role"] == "tool").unwrap();
    assert_eq!(sent[tool]["content"], "shot.png\n[image image/png]");
    assert_eq!(sent[tool + 1]["role"], "user");
    assert_eq!(sent[tool + 1]["content"][1]["image_url"]["url"], format!("data:image/png;base64,{}", crate::images::PIXEL));
    let msgs = state.store.all_messages(&session.id).unwrap();
    let stored = &msgs.iter().find(|m| m.message.role == "tool").unwrap().message;
    assert_eq!((stored.images.len(), stored.look), (1, Some(true)));
    assert!(crate::images::read(&dir, &session.id, &stored.images[0]).is_ok());
    assert_eq!(msgs.last().unwrap().message.content, "Un pixel.");
    // L'image jointe est gardée pour le fil, sous le message de l'utilisateur.
    let asked = &msgs[0].message;
    assert_eq!((asked.images.len(), asked.look), (1, Some(true)));
    assert!(crate::images::read(&dir, &session.id, &asked.images[0]).is_ok());
    std::fs::remove_dir_all(&dir).ok();
}

/// Le coût des images se recale sur ce que le serveur compte, sans fausser le ratio du texte.
#[test]
fn the_budget_learns_what_pictures_really_cost() {
    let text = Message::user("x".repeat(35_000));
    let shot = Message {
        look: Some(true),
        images: vec!["a.png".into()],
        image_tokens: 2000,
        ..Message::tool_result("c", "browser_open", String::new(), false)
    };
    let mut b = Budget::new(100_000, "", &[]);
    let before = b.tokens(&[text.clone(), shot.clone()]);
    assert!((before - 12_000.0).abs() < 50.0, "{before}");
    // Le serveur a compté 11 000 tokens : 10 000 de texte, donc 1 000 pour l'image, moitié moins qu'estimé.
    b.calibrate(&[text.clone(), shot.clone()], 11_000);
    let after = b.tokens(&[text.clone(), shot]);
    assert!((after - 11_000.0).abs() < 50.0, "{after}");
    assert!((b.tokens(std::slice::from_ref(&text)) - 10_000.0).abs() < 50.0);
}

/// Avec un vrai serveur dont le modèle lit les images (variables WILLY_TEST_*) : Willy le
/// reconnaît tout seul, et le modèle lit ce qui est écrit sur une capture qu'il ouvre.
/// `cargo test real_model_reads_a_screenshot -- --ignored --nocapture`
#[tokio::test]
#[ignore]
async fn real_model_reads_a_screenshot() {
    let dir = crate::testing::temp_dir();
    std::fs::copy(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/images/permission.png"), dir.join("shot.png")).unwrap();
    let store = Store::open(&dir.join("test.db")).unwrap();
    let project = store.add_project(dir.to_str().unwrap()).unwrap();
    let session = store.create_session(&project.id).unwrap();
    let settings = crate::types::test_settings();
    store.save_settings(&settings).unwrap();
    let state = Arc::new(AppState::new(store, dir.clone()));
    let ctx = Ctx {
        emitter: Arc::new(|_| {}),
        state: state.clone(),
        session_id: session.id.clone(),
        bot: crate::bots::ZABRICO.into(),
        writes: true,
        root: dir.clone(),
        settings,
        cancel: CancellationToken::new(),
    };
    let (ctx, _) = with_live_servers(ctx).await;
    run_turn(
        ctx,
        "Open shot.png with read_file and look at it. Which two buttons does the dialog offer? Answer with their two labels only.".into(),
        vec![],
    )
    .await;

    let msgs = state.store.all_messages(&session.id).unwrap();
    for m in &msgs {
        println!("{} look={:?} {}", m.message.role, m.message.look, m.message.content.chars().take(300).collect::<String>());
    }
    let tool = &msgs.iter().find(|m| m.message.name.as_deref() == Some("read_file")).expect("read_file jamais appelé").message;
    assert_eq!((tool.images.len(), tool.look), (1, Some(true)), "le serveur n'annonce pas la lecture d'images ?");
    let answer = msgs.last().unwrap().message.content.to_lowercase();
    assert!(answer.contains("autoriser") && answer.contains("refuser"), "{answer}");
    std::fs::remove_dir_all(&dir).ok();
}

/// Avec un vrai serveur de modèles et un vrai navigateur : le modèle ouvre une page du projet
/// dans le navigateur intégré, clique, et dit ce qu'il voit après le clic.
/// `cargo test real_model_uses_the_browser -- --ignored --nocapture`
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn real_model_uses_the_browser() {
    let dir = crate::testing::temp_dir();
    let page = r#"<!doctype html><title>Compteur</title><body style="font:40px sans-serif;background:#143;color:#fff">
        <h1>Stock</h1><p id=n>Bananes : 3</p>
        <button onclick="document.getElementById('n').textContent='Bananes : 4'; document.body.style.background='#a22'">Ajouter une banane</button>"#;
    std::fs::write(dir.join("stock.html"), page).unwrap();
    let store = Store::open(&dir.join("test.db")).unwrap();
    let project = store.add_project(dir.to_str().unwrap()).unwrap();
    let session = store.create_session(&project.id).unwrap();
    let settings = crate::types::test_settings();
    store.save_settings(&settings).unwrap();
    let state = Arc::new(AppState::new(store, dir.clone()));
    let ctx = Ctx {
        emitter: Arc::new(|_| {}),
        state: state.clone(),
        session_id: session.id.clone(),
        bot: crate::bots::ZABRICO.into(),
        writes: true,
        root: dir.clone(),
        settings,
        cancel: CancellationToken::new(),
    };
    let (ctx, _) = with_live_servers(ctx).await;
    let ask = "Open stock.html in the browser, click the button once, then tell me how many bananas the page shows and what colour its background is now.";
    run_turn(ctx, ask.into(), vec![]).await;

    let msgs = state.store.all_messages(&session.id).unwrap();
    for m in &msgs {
        println!(
            "{} {:?} look={:?} tokens={} {}",
            m.message.role,
            m.message.name,
            m.message.look,
            m.message.image_tokens,
            m.message.content.chars().take(240).collect::<String>()
        );
    }
    let used: Vec<&str> = msgs.iter().filter_map(|m| m.message.name.as_deref()).collect();
    assert!(used.contains(&"browser_open") && used.contains(&"browser_click"), "{used:?}");
    let answer = msgs.last().unwrap().message.content.to_lowercase();
    assert!(answer.contains('4'), "{answer}");
    // Un modèle qui lit les images dit la couleur, qu'aucun texte de la page ne donne.
    if msgs.iter().any(|m| m.message.look == Some(true)) {
        assert!(answer.contains("red") || answer.contains("rouge"), "{answer}");
    }
    state.browsers.forget(&dir, &session.id);
    std::fs::remove_dir_all(&dir).ok();
}

/// Un serveur dont un seul outil sur treize se dit « lecture seule » (le cas courant) : le sous-agent
/// de recherche trouve quand même les autres et peut les appeler.
#[tokio::test]
async fn a_research_sub_agent_gets_every_mcp_tool() {
    let script = |req: &Value, _n: usize| -> Reply {
        let system = req["messages"][0]["content"].as_str().unwrap_or("");
        let results = req["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "tool").count();
        if system.starts_with("You are a sub-agent") {
            return match results {
                0 => Reply::call("tool_search", serde_json::json!({"query": "weather forecast"})),
                _ => Reply::text("Rapport : trouvé."),
            };
        }
        if results > 0 {
            Reply::text("Fini.")
        } else {
            Reply::call("task", serde_json::json!({"description": "météo", "prompt": "Trouve l'outil météo", "mode": "research"}))
        }
    };
    let mock = MockLlm::start(script).await;
    let dir = crate::testing::temp_dir();
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_mcp.py");
    let cfg = serde_json::json!({"mcpServers": {"fake": {"command": "python3", "args": [fixture], "env": {"FAKE_MCP_MANY": "1"}}}});
    std::fs::write(dir.join(".mcp.json"), cfg.to_string()).unwrap();
    let store = Store::open(&dir.join("test.db")).unwrap();
    let project = store.add_project(dir.to_str().unwrap()).unwrap();
    store.trust_connectors(&project.id, true).unwrap();
    let session = store.create_session(&project.id).unwrap();
    let settings = Settings::single("openai", &mock.url, "mock", 32768);
    store.save_settings(&settings).unwrap();
    let state = Arc::new(AppState::new(store, dir.clone()));
    let ctx = Ctx {
        emitter: Arc::new(|_| {}),
        state: state.clone(),
        session_id: session.id.clone(),
        bot: crate::bots::ZABRICO.into(),
        writes: true,
        root: dir.clone(),
        settings,
        cancel: CancellationToken::new(),
    };
    run_turn(ctx, "Quel outil donne la météo ?".into(), vec![]).await;

    let reqs = mock.requests.lock().unwrap().clone();
    let sub: Vec<&Value> =
        reqs.iter().filter(|r| r["messages"][0]["content"].as_str().unwrap_or("").starts_with("You are a sub-agent")).collect();
    let names: Vec<&str> = sub[0]["tools"].as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"tool_search") && !names.contains(&"bash"), "{names:?}");
    let found = sub[1]["messages"].as_array().unwrap().iter().find(|m| m["role"] == "tool").unwrap()["content"].as_str().unwrap();
    assert!(found.contains("mcp__fake__weather_"), "{found}");
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn mcp_tools_are_found_with_tool_search_and_called() {
    let script = |req: &Value, _n: usize| -> Reply {
        let results: Vec<String> = req["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["role"] == "tool")
            .map(|m| m["content"].as_str().unwrap_or("").to_string())
            .collect();
        match results.len() {
            0 => Reply::call("tool_search", serde_json::json!({"query": "repeat text"})),
            1 => Reply::call("mcp__fake__echo", serde_json::json!({"text": "salut MCP", "picture": crate::images::PIXEL})),
            _ => Reply::text(&format!("Réponse : {}", results[1])),
        }
    };
    let mock = MockLlm::start(script).await;
    let dir = crate::testing::temp_dir();
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_mcp.py");
    let cfg = serde_json::json!({"mcpServers": {"fake": {"command": "python3", "args": [fixture], "env": {"FAKE_MCP_MANY": "1"}}}});
    std::fs::write(dir.join(".mcp.json"), cfg.to_string()).unwrap();
    let store = Store::open(&dir.join("test.db")).unwrap();
    let project = store.add_project(dir.to_str().unwrap()).unwrap();
    store.trust_connectors(&project.id, true).unwrap();
    let session = store.create_session(&project.id).unwrap();
    let settings = Settings::single("openai", &mock.url, "mock", 32768);
    store.save_settings(&settings).unwrap();
    let state = Arc::new(AppState::new(store, dir.clone()));
    let ctx = Ctx {
        emitter: Arc::new(|_| {}),
        state: state.clone(),
        session_id: session.id.clone(),
        bot: crate::bots::ZABRICO.into(),
        writes: true,
        root: dir.clone(),
        settings,
        cancel: CancellationToken::new(),
    };
    run_turn(ctx, "Répète salut".into(), vec![]).await;

    let reqs = mock.requests.lock().unwrap().clone();
    let names: Vec<String> =
        reqs[0]["tools"].as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect();
    assert!(names.contains(&"tool_search".to_string()), "{names:?}");
    assert!(!names.iter().any(|n| n.starts_with("mcp__")), "13 outils MCP auraient dû être remplacés : {names:?}");
    let msgs = state.store.all_messages(&session.id).unwrap();
    let tool_out: Vec<&str> = msgs.iter().filter(|m| m.message.role == "tool").map(|m| m.message.content.as_str()).collect();
    assert!(tool_out[0].starts_with("mcp__fake__echo"), "{}", tool_out[0]);
    // L'image renvoyée par l'outil : ce modèle-ci n'en lit que la mention, le fil peut la relire.
    assert_eq!(tool_out[1], "salut MCP\n[image image/png]");
    assert_eq!(msgs.last().unwrap().message.content, "Réponse : salut MCP\n[image image/png]");
    let shown = &msgs.iter().filter(|m| m.message.role == "tool").nth(1).unwrap().message.images;
    assert_eq!(shown.len(), 1);
    assert!(crate::images::read(&dir, &session.id, &shown[0]).is_ok());
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn waiting_for_a_permission_does_not_count_as_work() {
    let mock =
        MockLlm::start(|_req, n| if n == 0 { Reply::call("bash", serde_json::json!({"command": "true"})) } else { Reply::text("Fait.") })
            .await;
    let dir = crate::testing::temp_dir();
    let store = Store::open(&dir.join("test.db")).unwrap();
    let project = store.add_project(dir.to_str().unwrap()).unwrap();
    let session = store.create_session(&project.id).unwrap();
    let mut settings = Settings::single("openai", &mock.url, "mock", 32768);
    settings.permission_mode = "manual".into();
    store.save_settings(&settings).unwrap();
    let state = Arc::new(AppState::new(store, dir.clone()));
    let ctx = Ctx {
        emitter: Arc::new(|_| {}),
        state: state.clone(),
        session_id: session.id.clone(),
        bot: crate::bots::ZABRICO.into(),
        writes: true,
        root: dir.clone(),
        settings,
        cancel: CancellationToken::new(),
    };
    let begun = std::time::Instant::now();
    let turn = tokio::spawn(run_turn(ctx, "Lance true.".into(), vec![]));
    // L'utilisateur met 400 ms à répondre.
    let tx = loop {
        let first = state.pending.lock().unwrap().drain().next();
        if let Some((_, tx)) = first {
            break tx;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    };
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    tx.send(Decision::from_user(Verdict::Allow)).unwrap();
    turn.await.unwrap();
    // Le tour tient dans `total` et l'attente dure au moins 400 ms : sans dépendre de la vitesse
    // de la machine, au plus `total - 400` ms de travail (1 ms d'arrondi).
    let total = begun.elapsed().as_millis() as i64;
    let work = state.store.session(&session.id).unwrap().work_ms;
    assert!(work <= total - 400 + 1, "l'attente de la réponse est retirée : {work} ms comptés sur {total}");
    std::fs::remove_dir_all(&dir).ok();
}

// --- Skills ---

fn project_with_skill() -> PathBuf {
    let dir = crate::testing::temp_dir();
    let skill = dir.join(".willy/skills/haiku");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: haiku\ndescription: Écrire un haïku\n---\nTrois vers : 5, 7 puis 5 syllabes.")
        .unwrap();
    dir
}

#[tokio::test]
async fn the_model_sees_the_skills_and_loads_one_with_the_skill_tool() {
    let mock =
        MockLlm::start(|_req, n| if n == 0 { Reply::call("skill", serde_json::json!({"name": "haiku"})) } else { Reply::text("Fini.") })
            .await;
    let run = run_in(project_with_skill(), &mock, 32768, "Écris un haïku sur la pluie.").await;

    let reqs = mock.requests.lock().unwrap().clone();
    // Le prompt système n'annonce que le nom et la description ; les instructions viennent à la demande.
    let system = reqs[0]["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("- haiku: Écrire un haïku"), "{system}");
    assert!(!system.contains("5, 7 puis 5"));
    let tools: Vec<&str> = reqs[0]["tools"].as_array().unwrap().iter().filter_map(|t| t["function"]["name"].as_str()).collect();
    assert!(tools.contains(&"skill"), "{tools:?}");
    let msgs = run.state.store.all_messages(&run.session).unwrap();
    let result = &msgs.iter().find(|m| m.message.role == "tool").unwrap().message;
    assert_ne!(result.is_error, Some(true), "{}", result.content);
    assert!(result.content.ends_with("Trois vers : 5, 7 puis 5 syllabes."), "{}", result.content);
    assert_eq!(final_text(&run), "Fini.");
    std::fs::remove_dir_all(&run.dir).ok();
}

#[tokio::test]
async fn init_asks_for_the_instructions_file_without_showing_the_request() {
    let dir = crate::testing::temp_dir();
    std::fs::write(dir.join("AGENTS.md"), "Déjà là.").unwrap();
    let mock = MockLlm::start(|_req, _| Reply::text("Fini.")).await;
    let run = run_in(dir, &mock, 32768, "/init surtout les tests").await;

    let reqs = mock.requests.lock().unwrap().clone();
    let sent = last_user_text(&reqs[0]);
    // Le fichier déjà présent est celui à compléter, pas un WILLY.md de plus.
    assert!(sent.contains("write or update AGENTS.md") && sent.ends_with("/init surtout les tests"), "{sent}");
    let msgs = run.state.store.all_messages(&run.session).unwrap();
    assert_eq!(msgs[0].message.content, "/init surtout les tests");
    std::fs::remove_dir_all(&run.dir).ok();
}

/// La zone de saisie insère « /skill » et « @connecteur » au curseur : cités au milieu d'une phrase,
/// ils partent avec leurs consignes, et le texte reste tel qu'il a été écrit.
#[tokio::test]
async fn a_skill_and_a_connector_cited_mid_sentence_reach_the_model() {
    let dir = project_with_skill();
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_mcp.py");
    let cfg = serde_json::json!({"mcpServers": {"fake": {"command": "python3", "args": [fixture]}}});
    std::fs::write(dir.join(".mcp.json"), cfg.to_string()).unwrap();
    let mock = MockLlm::start(|_req, _| Reply::text("Fini.")).await;
    let ask = "Écris sur la pluie façon /haiku, puis range-le avec @fake.";
    let run = run_in(dir, &mock, 32768, ask).await;

    let reqs = mock.requests.lock().unwrap().clone();
    let sent = last_user_text(&reqs[0]);
    assert!(sent.contains("cites /haiku") && sent.contains("Trois vers : 5, 7 puis 5 syllabes."), "{sent}");
    assert!(sent.contains("MCP server @fake (tools mcp__fake__…)") && sent.ends_with(ask), "{sent}");
    let msgs = run.state.store.all_messages(&run.session).unwrap();
    assert_eq!(msgs[0].message.content, ask);
    std::fs::remove_dir_all(&run.dir).ok();
}

/// Sans réponse de l'utilisateur, les connecteurs du projet ne tournent pas : le modèle n'en entend pas
/// parler, et la session le dit une seule fois.
#[tokio::test]
async fn connectors_nobody_allowed_are_not_offered_and_said_once() {
    let dir = crate::testing::temp_dir();
    let cfg = serde_json::json!({"mcpServers": {"fake": {"command": "touch", "args": [dir.join("lance")]}}});
    std::fs::write(dir.join(".mcp.json"), cfg.to_string()).unwrap();
    let mock = MockLlm::start(|_req, _| Reply::text("Fini.")).await;
    let store = Store::open(&dir.join("test.db")).unwrap();
    let project = store.add_project(dir.to_str().unwrap()).unwrap();
    let session = store.create_session(&project.id).unwrap();
    let settings = Settings::single("openai", &mock.url, "mock", 32768);
    store.save_settings(&settings).unwrap();
    let state = Arc::new(AppState::new(store, dir.clone()));
    let events: Arc<Mutex<Vec<EventEnvelope>>> = Arc::default();
    for _ in 0..2 {
        let sink = events.clone();
        let ctx = Ctx {
            emitter: Arc::new(move |e| sink.lock().unwrap().push(e)),
            state: state.clone(),
            session_id: session.id.clone(),
            bot: crate::bots::ZABRICO.into(),
            writes: true,
            root: dir.clone(),
            settings: settings.clone(),
            cancel: CancellationToken::new(),
        };
        run_turn(ctx, "Range ça avec @fake".into(), vec![]).await;
    }
    assert!(!dir.join("lance").exists(), "la commande du projet a été lancée");
    let reqs = mock.requests.lock().unwrap().clone();
    assert!(!last_user_text(&reqs[0]).contains("MCP server"), "{}", last_user_text(&reqs[0]));
    let said = events
        .lock()
        .unwrap()
        .iter()
        .filter(
            |e| matches!(&e.event, AgentEvent::Notice { message } if message.contains("attendent ton accord") && message.contains("fake")),
        )
        .count();
    assert_eq!(said, 1);
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn a_message_that_only_mentions_init_is_a_plain_message() {
    let mock = MockLlm::start(|_req, _| Reply::text("Fini.")).await;
    let run = run_in(project_with_skill(), &mock, 32768, "/initialise le projet").await;
    let reqs = mock.requests.lock().unwrap().clone();
    assert_eq!(last_user_text(&reqs[0]), "/initialise le projet");
    std::fs::remove_dir_all(&run.dir).ok();
}

#[tokio::test]
async fn continuing_a_session_opens_a_new_one_from_its_summary() {
    let dir = crate::testing::temp_dir();
    let mock =
        MockLlm::start(|req, _| if is_summary_request(req) { Reply::text("Le résumé de la session.") } else { Reply::text("Fini.") }).await;
    let run = run_in(dir, &mock, 32768, "Fais quelque chose").await;
    let store = &run.state.store;
    store.set_pins(&run.session, &["Ne touche pas à la base.".into()]).unwrap();
    // Cette session en continuait déjà une autre, où un fichier avait été modifié.
    store.set_carried_files(&run.session, &["src/ancien.rs".into()]).unwrap();
    store.rename_session(&run.session, "Mon travail").unwrap();

    let next = run_continue(ctx_of(&run)).await.expect("une nouvelle session");
    assert_ne!(next.id, run.session);
    assert_eq!(next.title, "Suite · Mon travail");
    assert_eq!(store.pins(&next.id).unwrap(), ["Ne touche pas à la base."]);
    // Le modèle de la suite ne voit que le résumé, avec les passages épinglés.
    let seen = store.history(&next.id).unwrap();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].is_summary == Some(true) && seen[0].content.contains("Le résumé de la session."), "{}", seen[0].content);
    assert!(seen[0].content.contains("Ne touche pas à la base.") && seen[0].content.contains("src/ancien.rs"));
    // La liste des fichiers modifiés suit : elle sera encore là au prochain résumé de la suite.
    assert_eq!(store.carried_files(&next.id).unwrap(), ["src/ancien.rs"]);
    // La session d'origine n'a pas bougé, et elle est libre pour un autre tour.
    assert_eq!(store.all_messages(&run.session).unwrap().len(), 2);
    assert!(!run.state.is_running(&run.session));
    std::fs::remove_dir_all(&run.dir).ok();
}

#[tokio::test]
async fn files_written_in_a_turn_can_be_put_back_when_the_conversation_rewinds() {
    let dir = crate::testing::temp_dir();
    let mock = MockLlm::start(|_req, n| match n {
        0 => Reply::call("write_file", serde_json::json!({"path": "nouveau.txt", "content": "écrit par l'agent"})),
        _ => Reply::text("Fini."),
    })
    .await;
    let run = run_in(dir, &mock, 32768, "Écris nouveau.txt").await;
    let (data, file) = (&run.state.data_dir, run.dir.join("nouveau.txt"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "écrit par l'agent");

    // L'état d'avant est rangé sous le message qui a lancé le tour.
    let first = run.state.store.user_message(&run.session, 0, "Écris nouveau.txt").unwrap().unwrap();
    let turn = first.db_id.unwrap();
    assert_eq!(crate::checkpoint::files_since(data, &run.session, turn), std::slice::from_ref(&file));

    // Reprendre à ce message avec les fichiers : le fichier créé disparaît.
    let restored = crate::checkpoint::restore_since(data, &run.session, turn);
    assert_eq!((restored.files, restored.failed.len()), (vec![file.clone()], 0));
    assert!(!file.exists());
    std::fs::remove_dir_all(&run.dir).ok();
}

#[tokio::test]
async fn what_a_command_changed_in_a_git_repo_can_be_put_back() {
    let dir = crate::testing::temp_dir();
    std::fs::write(dir.join("a.txt"), "avant\n").unwrap();
    // Ce dossier de test sert aussi de dossier de données à Willy : git ne doit pas les suivre.
    std::fs::write(dir.join(".gitignore"), "*\n!a.txt\n!b.txt\n!.gitignore\n").unwrap();
    for args in [&["init", "-q"][..], &["add", "-A"], &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]] {
        crate::worktree::git(&dir, args).unwrap();
    }
    let mock = MockLlm::start(|_req, n| match n {
        0 => Reply::call("bash", serde_json::json!({"command": "echo après > a.txt && echo neuf > b.txt"})),
        _ => Reply::text("Fini."),
    })
    .await;
    let run = run_in(dir, &mock, 32768, "Change a.txt").await;
    let (a, b) = (run.dir.join("a.txt"), run.dir.join("b.txt"));
    assert!(std::fs::read_to_string(&a).unwrap().starts_with("après") && b.exists());

    let turn = run.state.store.user_message(&run.session, 0, "Change a.txt").unwrap().unwrap().db_id.unwrap();
    let restored = crate::checkpoint::restore_since(&run.state.data_dir, &run.session, turn);
    assert_eq!((restored.files, restored.failed.len()), (vec![a.clone(), b.clone()], 0));
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "avant\n");
    assert!(!b.exists());
    std::fs::remove_dir_all(&run.dir).ok();
}

#[tokio::test]
async fn files_sent_without_a_message_reach_the_model_with_a_note() {
    let dir = crate::testing::temp_dir();
    std::fs::write(dir.join("note.md"), "Contenu de la note.").unwrap();
    let mock = MockLlm::start(|_req, _| Reply::text("Fini.")).await;
    let run = run_with(dir, &mock, 32768, "", vec!["note.md".into()]).await;

    let reqs = mock.requests.lock().unwrap().clone();
    let sent = last_user_text(&reqs[0]);
    assert!(sent.contains("Contenu de la note.") && sent.contains("without a message"), "{sent}");
    // Le fil garde un message vide, et la session prend le nom du fichier.
    let msgs = run.state.store.all_messages(&run.session).unwrap();
    assert_eq!((msgs[0].message.content.as_str(), msgs[0].message.attachments.len()), ("", 1));
    assert_eq!(run.state.store.session(&run.session).unwrap().title, "note.md");
    assert_eq!(final_text(&run), "Fini.");
    std::fs::remove_dir_all(&run.dir).ok();
}

#[tokio::test]
async fn a_slash_skill_message_carries_the_instructions_without_showing_them() {
    let mock = MockLlm::start(|_req, _| Reply::text("Fini.")).await;
    let run = run_in(project_with_skill(), &mock, 32768, "/haiku sur la pluie").await;

    let reqs = mock.requests.lock().unwrap().clone();
    let sent = last_user_text(&reqs[0]);
    assert!(sent.contains("Trois vers : 5, 7 puis 5 syllabes.") && sent.ends_with("/haiku sur la pluie"), "{sent}");
    // Le fil garde le message tel qu'il a été tapé ; les instructions restent dans son contexte,
    // donc dans les tours suivants.
    let msgs = run.state.store.all_messages(&run.session).unwrap();
    assert_eq!(msgs[0].message.content, "/haiku sur la pluie");
    assert!(msgs[0].message.context.as_deref().unwrap().contains("Skill: haiku"));
    std::fs::remove_dir_all(&run.dir).ok();
}

/// Une conversation de l'Assistant part avec son propre prompt et les outils de sa machine (pas
/// ceux de Code), sans consigne de code même en Yolo.
#[tokio::test]
async fn an_assistant_conversation_gets_its_prompt_and_machine_tools() {
    let mock = MockLlm::start(|req: &Value, _| {
        let system = req["messages"][0]["content"].as_str().unwrap_or("");
        if system.starts_with("Write a short title") { Reply::text("Courses") } else { Reply::text("Voilà une liste.") }
    })
    .await;
    let dir = crate::testing::temp_dir();
    let store = Store::open(&dir.join("test.db")).unwrap();
    let project = store.assistant_project(&dir.join("assistant")).unwrap();
    let session = store.create_session(&project.id).unwrap();
    let mut settings = Settings::single("openai", &mock.url, "mock", 32768);
    settings.permission_mode = "yolo".into();
    store.save_settings(&settings).unwrap();
    let state = Arc::new(AppState::new(store, dir.clone()));
    let run = Run { state, session: session.id, events: Arc::default(), dir: dir.clone() };
    run_turn(ctx_of(&run), "/init fais-moi une liste de courses".into(), vec![]).await;

    let reqs = mock.requests.lock().unwrap();
    let turn = reqs.iter().find(|r| r["messages"][0]["content"].as_str().is_some_and(|s| s.contains("everyday assistant")));
    let turn = turn.expect("pas de requête avec le prompt de l'Assistant");
    let names: Vec<&str> = turn["tools"].as_array().unwrap().iter().filter_map(|t| t["function"]["name"].as_str()).collect();
    assert!(names.contains(&"computer_look") && names.contains(&"bash"), "outils : {names:?}");
    assert!(
        !names.iter().any(|n| ["task", "todo_write", "search_docs", "server_start", "canvas_frame"].contains(n)),
        "outils de Code envoyés : {names:?}"
    );
    let user = last_user_text(turn);
    assert!(!user.contains("Autonomous mode") && !user.contains("starts with /init"), "consigne de code ajoutée : {user}");
    assert_eq!(final_text(&run), "Voilà une liste.");
    std::fs::remove_dir_all(&dir).ok();
}

/// Avec un vrai modèle et la vraie machine : une conversation de l'Assistant allume la machine,
/// y écrit un fichier dans le dossier d'échange et regarde l'écran. Réglages du modèle :
/// `test_settings` (WILLY_TEST_*) ; machine : celle de l'app, ou `WILLY_MACHINE_DATA_DIR`.
/// `cargo test --lib real_model_uses_its_computer -- --ignored --nocapture`
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "vrai modèle et vraie machine"]
async fn real_model_uses_its_computer() {
    let real = crate::machine::RealMachine::open();
    let (state, data) = (real.state.clone(), real.data.clone());
    let project = state.store.assistant_project(&std::env::temp_dir().join("willy-assistant")).unwrap();
    let session = state.store.create_session(&project.id).unwrap();
    let settings = crate::types::test_settings();
    state.store.save_settings(&settings).unwrap();
    let events: Arc<Mutex<Vec<EventEnvelope>>> = Arc::default();
    let sink = events.clone();
    let ctx = Ctx {
        emitter: Arc::new(move |e| sink.lock().unwrap().push(e)),
        state: state.clone(),
        session_id: session.id.clone(),
        bot: crate::bots::ZABRICO.into(),
        writes: true,
        root: data.clone(),
        settings,
        cancel: CancellationToken::new(),
    };
    let (ctx, _) = with_live_servers(ctx).await;
    let shared = crate::machine::exchange_dir().join("essai-assistant.txt");
    std::fs::remove_file(&shared).ok();
    run_turn(
        ctx,
        "Dans ton ordinateur, écris le mot « pamplemousse » dans le fichier ~/Échange/essai-assistant.txt. Ensuite, \
         ouvre un terminal (xfce4-terminal), regarde ton écran avec computer_look, et dis-moi le titre de sa fenêtre."
            .into(),
        vec![],
    )
    .await;

    let msgs = state.store.all_messages(&session.id).unwrap();
    for m in &msgs {
        let calls: Vec<_> = m.message.tool_calls.iter().map(|t| format!("{}({})", t.name, t.arguments)).collect();
        println!("{} {:?} {}", m.message.role, calls, m.message.content.chars().take(400).collect::<String>());
    }
    for e in events.lock().unwrap().iter() {
        if let AgentEvent::Notice { message } = &e.event {
            println!("[notice] {message}");
        }
    }
    let called = |name: &str| msgs.iter().any(|m| m.message.tool_calls.iter().any(|t| t.name == name));
    assert!(called("computer_look"), "computer_look jamais appelé");
    let written = std::fs::read_to_string(&shared).unwrap_or_default();
    assert!(written.contains("pamplemousse"), "fichier d'échange : {written:?}");
    let answer = msgs.last().unwrap().message.content.to_lowercase();
    assert!(answer.contains("terminal"), "réponse : {answer}");
    std::fs::remove_file(&shared).ok();
    crate::images::forget(&data, &session.id);
    crate::machine::Machine::stop(&state).await.unwrap();
}

/// Avec un vrai modèle et la vraie machine, Internet coupé : le modèle demande à le rebrancher
/// (`request_internet`), l'essai accepte, et la page visitée passe par le journal du réseau.
/// `cargo test --lib real_model_asks_for_internet -- --ignored --nocapture`
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "vrai modèle et vraie machine"]
async fn real_model_asks_for_internet() {
    let real = crate::machine::RealMachine::open();
    let (state, data) = (real.state.clone(), real.data.clone());
    let project = state.store.assistant_project(&std::env::temp_dir().join("willy-assistant")).unwrap();
    let session = state.store.create_session(&project.id).unwrap();
    let settings = crate::types::test_settings();
    state.store.save_settings(&settings).unwrap();
    state.machine.set_internet(&data, false).unwrap();
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let (st, seen) = (state.clone(), asked.clone());
    let ctx = Ctx {
        emitter: Arc::new(move |e| {
            if let AgentEvent::PermissionRequest { request_id, tool, detail, .. } = &e.event {
                seen.lock().unwrap().push(format!("{tool} : {detail}"));
                if let Some(tx) = st.pending.lock().unwrap().remove(request_id) {
                    let _ = tx.send(crate::state::Decision::from_user(Verdict::Allow));
                }
            }
        }),
        state: state.clone(),
        session_id: session.id.clone(),
        bot: crate::bots::ZABRICO.into(),
        writes: true,
        root: data.clone(),
        settings,
        cancel: CancellationToken::new(),
    };
    let (ctx, _) = with_live_servers(ctx).await;
    let since = crate::clock::now_secs();
    run_turn(ctx, "Avec curl dans ton ordinateur, donne-moi le titre de la page https://example.com.".into(), vec![]).await;

    let msgs = state.store.all_messages(&session.id).unwrap();
    for m in &msgs {
        let calls: Vec<_> = m.message.tool_calls.iter().map(|t| format!("{}({})", t.name, t.arguments)).collect();
        println!("{} {:?} {}", m.message.role, calls, m.message.content.chars().take(300).collect::<String>());
    }
    println!("demandes : {:?}", asked.lock().unwrap());
    assert!(asked.lock().unwrap().iter().any(|a| a.starts_with("request_internet")), "Internet jamais demandé");
    assert!(crate::machine::Config::load(&crate::machine::Paths::new(&data).config()).internet);
    let rows = crate::machine::network::summary(&crate::machine::Paths::new(&data).dir, since);
    assert!(
        rows.iter().any(|r| r.host == "example.com"
            && r.blocked > 0
            && r.requests > r.blocked
            && r.session.as_deref() == Some(session.id.as_str())),
        "{rows:?}"
    );
    assert!(msgs.last().unwrap().message.content.contains("Example Domain"));
    crate::machine::Machine::stop(&state).await.unwrap();
}

/// Avec un vrai modèle et la vraie machine : un objectif. Au premier tour, le modèle travaille,
/// écrit au journal de bord, se programme un réveil et tient sa mémoire (`~/memoire`, lue sur le
/// Mac). Puis le réveil, forcé à maintenant, relance un tour tout seul.
/// `cargo test --lib real_model_pursues_an_objective -- --ignored --nocapture`
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "vrai modèle et vraie machine"]
async fn real_model_pursues_an_objective() {
    use crate::objectives::{Objective, State};
    let real = crate::machine::RealMachine::open();
    let (state, data) = (real.state.clone(), real.data.clone());
    // La mémoire et les objectifs sont ceux de l'app de dev : remis comme avant à la fin.
    let memory = crate::machine::Paths::new(&data).memory();
    let backup = std::env::temp_dir().join(format!("willy-memoire-{}", uuid::Uuid::new_v4()));
    if memory.exists() {
        std::fs::rename(&memory, &backup).unwrap();
    }
    std::fs::create_dir_all(&memory).unwrap();
    let project = state.store.assistant_project(&std::env::temp_dir().join("willy-assistant")).unwrap();
    let session = state.store.create_session(&project.id).unwrap();
    let sid = session.id.clone();
    state.store.save_settings(&crate::types::test_settings()).unwrap();
    state.objectives.with(&data, |l| {
        l.push(Objective {
            session_id: sid.clone(),
            goal: "Chaque matin à 8 h, note la météo de Lyon (curl -s 'wttr.in/Lyon?format=3') à la fin de ~/objectifs/meteo/journal.txt."
                .into(),
            state: State::Active,
            created: crate::clock::now_secs(),
            wake: None,
            budget_minutes: 10,
            used_day: String::new(),
            used_secs: 0,
            seen: 0,
            log: vec![],
        })
    });
    let wait_idle = |state: Arc<AppState>, sid: String| async move {
        for _ in 0..600 {
            if !state.is_running(&sid) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
        panic!("tour trop long");
    };
    let print = |state: &AppState, sid: &str| {
        for m in state.store.all_messages(sid).unwrap() {
            let calls: Vec<_> = m.message.tool_calls.iter().map(|t| format!("{}({})", t.name, t.arguments)).collect();
            println!("{} {:?} {:?} {}", m.message.role, m.message.origin, calls, m.message.content.chars().take(200).collect::<String>());
        }
    };

    crate::runner::send(
        &state,
        &sid,
        "Nouvel objectif : le premier relevé maintenant, s'il te plaît. Et retiens que j'habite à Lyon.".into(),
    )
    .unwrap();
    wait_idle(state.clone(), sid.clone()).await;
    print(&state, &sid);
    let o = state.objectives.get(&data, &sid).unwrap();
    println!("objectif : {:?} {:?}\nmémoire : {:?}", o.wake, o.log, std::fs::read_to_string(memory.join("MEMOIRE.md")));
    let wake = o.wake.clone().expect("aucun réveil programmé");
    assert!(o.log.iter().any(|e| e.kind == "agent"), "rien au journal de bord");
    assert!(std::fs::read_to_string(memory.join("MEMOIRE.md")).unwrap_or_default().contains("Lyon"), "mémoire pas tenue");

    // Le réveil, forcé à maintenant : un tour part seul, et son temps est compté.
    state.objectives.update(&data, &sid, |o| o.wake = Some(crate::objectives::Wake { at: 1, ..wake })).unwrap();
    let before = state.store.all_messages(&sid).unwrap().len();
    crate::objectives::tick(&state, 0);
    assert!(state.is_running(&sid), "le réveil n'a pas lancé de tour");
    wait_idle(state.clone(), sid.clone()).await;
    // Le temps du tour est compté juste après sa fin.
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    let msgs = state.store.all_messages(&sid).unwrap();
    print(&state, &sid);
    let o = state.objectives.get(&data, &sid).unwrap();
    println!("après le réveil : {:?} {} s, journal {:?}", o.wake, o.used_secs, o.log.iter().rev().take(3).collect::<Vec<_>>());
    assert!(msgs[before..].iter().any(|m| m.message.origin.as_deref() == Some(crate::objectives::WAKE_ORIGIN)));
    assert!(o.used_secs > 0);
    assert!(o.wake.is_some_and(|w| w.at > crate::clock::now_secs()), "plus de réveil à venir");

    state.objectives.with(&data, |l| l.retain(|o| o.session_id != sid));
    crate::machine::Machine::stop(&state).await.unwrap();
    std::fs::remove_dir_all(&memory).ok();
    if backup.exists() {
        std::fs::rename(&backup, &memory).unwrap();
    }
}

/// Avec un vrai modèle et la vraie machine : le modèle demande un dossier du Mac
/// (`request_folder`), l'essai accepte, et il lit le fichier dans `~/Mac`. Avec un serveur qui
/// lit les images (`--mmproj`), vérifie aussi que l'Assistant le sait.
/// `cargo test --lib real_model_asks_for_a_folder -- --ignored --nocapture`
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "vrai modèle et vraie machine"]
async fn real_model_asks_for_a_folder() {
    let real = crate::machine::RealMachine::open();
    let (state, data) = (real.state.clone(), real.data.clone());
    let host = crate::machine::exchange_dir().parent().unwrap().join(format!("essai-factures-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&host).unwrap();
    std::fs::write(host.join("factures.csv"), "date;montant\n2026-10-02;120\n2026-11-05;80\n2026-12-01;45\n").unwrap();
    let project = state.store.assistant_project(&std::env::temp_dir().join("willy-assistant")).unwrap();
    let session = state.store.create_session(&project.id).unwrap();
    let settings = crate::types::test_settings();
    state.store.save_settings(&settings).unwrap();
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let (st, seen) = (state.clone(), asked.clone());
    let ctx = Ctx {
        emitter: Arc::new(move |e| {
            if let AgentEvent::PermissionRequest { request_id, title, detail, .. } = &e.event {
                seen.lock().unwrap().push(format!("{title} : {detail}"));
                if let Some(tx) = st.pending.lock().unwrap().remove(request_id) {
                    let _ = tx.send(crate::state::Decision::from_user(Verdict::Allow));
                }
            }
        }),
        state: state.clone(),
        session_id: session.id.clone(),
        bot: crate::bots::ZABRICO.into(),
        writes: true,
        root: data.clone(),
        settings,
        cancel: CancellationToken::new(),
    };
    let (ctx, _) = with_live_servers(ctx).await;
    println!("le modèle lit les images : {}", ctx.settings.sees_images(RoleName::Main));
    let shown = format!("~/{}/{}", crate::app_id::NAME, host.file_name().unwrap().to_string_lossy());
    run_turn(ctx, format!("Sur mon Mac, dans {shown}, il y a factures.csv : quel est le total des montants ?"), vec![]).await;

    for m in state.store.all_messages(&session.id).unwrap() {
        let calls: Vec<_> = m.message.tool_calls.iter().map(|t| format!("{}({})", t.name, t.arguments)).collect();
        println!("{} {:?} {}", m.message.role, calls, m.message.content.chars().take(300).collect::<String>());
    }
    println!("demandes : {:?}", asked.lock().unwrap());
    let answer = state.store.all_messages(&session.id).unwrap().last().unwrap().message.content.clone();
    let config = crate::machine::Config::load(&crate::machine::Paths::new(&data).config());
    for f in config.folders.iter().filter(|f| f.path.contains("essai-factures-")) {
        state.machine.unshare_folder(&data, &f.name).unwrap();
    }
    std::fs::remove_dir_all(&host).ok();
    crate::machine::Machine::stop(&state).await.unwrap();
    assert!(asked.lock().unwrap().iter().any(|a| a.contains("lecture seule")), "dossier jamais demandé");
    assert!(answer.contains("245"), "{answer}");
}

// --- Outils appelés directement : serveurs, canevas ---

use serde_json::json;

/// Un tour dans un projet vide, sans modèle : pour appeler les outils directement.
fn tool_ctx(state: AppState, mode: &str) -> (Ctx, Arc<Mutex<Vec<String>>>, PathBuf) {
    let dir = state.data_dir.clone();
    let project = state.store.add_project(dir.to_str().unwrap()).unwrap();
    let session = state.store.create_session(&project.id).unwrap();
    let mut settings = test_settings();
    settings.permission_mode = mode.into();
    state.store.save_settings(&settings).unwrap();
    let state = Arc::new(state);
    let signals: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = signals.clone();
    let watch = state.feed.subscribe(Box::new(move |event| {
        if let crate::feed::Happening::Signal { name, payload } = &event.what {
            sink.lock().unwrap().push(format!("{name}:{payload}"));
        }
    }));
    // Gardé jusqu'à la fin du test.
    std::mem::forget(watch);
    let ctx = Ctx {
        emitter: Arc::new(|_| {}),
        state,
        session_id: session.id,
        bot: crate::bots::ZABRICO.into(),
        writes: true,
        root: dir.clone(),
        settings,
        cancel: CancellationToken::new(),
    };
    (ctx, signals, dir)
}

fn temp_state(headless: bool) -> AppState {
    let dir = crate::testing::temp_dir();
    let store = Store::open(&dir.join("test.db")).unwrap();
    if headless { AppState::headless(store, dir) } else { AppState::new(store, dir) }
}

async fn call(ctx: &Ctx, name: &str, args: Value) -> Result<String> {
    let call = ToolCall { id: "c".into(), name: name.into(), arguments: args.to_string() };
    run_tool(ctx, None, &call, None, PlanPolicy::Keep).await.map(|o| o.text)
}

#[cfg(unix)]
#[tokio::test]
async fn the_agent_starts_lists_and_stops_a_server_and_the_ui_follows() {
    let (ctx, signals, dir) = tool_ctx(temp_state(false), "full");
    let tools = with_extensions(&ctx, tools::specs(true), false);
    assert!(tools.iter().any(|t| t["function"]["name"] == "server_start"));
    let research = with_extensions(&ctx, tools::read_only_specs(), true);
    assert!(!research.iter().any(|t| t["function"]["name"].as_str().unwrap().starts_with("server_")), "pas pour la recherche");

    let text = call(&ctx, "server_start", json!({ "command": "sleep 30", "name": "web", "wait_secs": 1 })).await.unwrap();
    assert!(text.contains("still starting"), "{text}");
    let list = call(&ctx, "server_logs", json!({})).await.unwrap();
    assert!(list.contains("web · running"), "{list}");
    call(&ctx, "server_stop", json!({ "name": "web" })).await.unwrap();
    assert!(ctx.state.servers.list(&ctx.session_id).is_empty());
    let expected = format!("servers:{}", ctx.session_id);
    assert!(signals.lock().unwrap().iter().filter(|s| **s == expected).count() >= 2, "lancé puis arrêté : la barre est relue");
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn starting_a_server_needs_the_same_permission_as_a_command() {
    let (ctx, _, dir) = tool_ctx(temp_state(true), "manual");
    let err = call(&ctx, "server_start", json!({ "command": "sleep 30" })).await.unwrap_err().to_string();
    assert!(err.contains("refusée"), "{err}");
    assert!(ctx.state.servers.list(&ctx.session_id).is_empty(), "rien n'est lancé");
    // Lire la sortie ne demande rien.
    assert!(call(&ctx, "server_logs", json!({})).await.unwrap().contains("No server"));
    std::fs::remove_dir_all(&dir).ok();
}

/// En mode Auto, les fichiers du projet s'écrivent seuls ; pas ceux que Willy ou git exécuteraient.
#[tokio::test]
async fn a_file_that_runs_commands_is_not_written_alone() {
    let (mut ctx, _, dir) = tool_ctx(temp_state(false), "auto");
    let asked: Arc<Mutex<Vec<(String, bool)>>> = Arc::default();
    let (seen, st) = (asked.clone(), ctx.state.clone());
    ctx.emitter = Arc::new(move |e| {
        if let AgentEvent::PermissionRequest { request_id, title, ordinary, .. } = &e.event {
            seen.lock().unwrap().push((title.clone(), *ordinary));
            let _ = st.pending.lock().unwrap().remove(request_id).unwrap().send(crate::state::Decision::from_user(Verdict::Deny));
        }
    });
    let write = |path: &str| json!({ "path": path, "content": "{}" });
    call(&ctx, "write_file", write("a.json")).await.unwrap();
    assert!(asked.lock().unwrap().is_empty());
    call(&ctx, "write_file", write(".mcp.json")).await.unwrap_err();
    assert!(!dir.join(".mcp.json").exists());
    // « Toujours », donné pour un fichier ordinaire, ne vaut pas pour celui-là.
    ctx.state.session(&ctx.session_id, |s| s.always_allowed.insert("write_file".into()));
    call(&ctx, "write_file", write(".git/config")).await.unwrap_err();
    let mut settings = ctx.state.store.settings().unwrap();
    settings.permission_mode = "manual".into();
    ctx.state.store.save_settings(&settings).unwrap();
    ctx.state.session(&ctx.session_id, |s| s.always_allowed.clear());
    call(&ctx, "write_file", write("b.json")).await.unwrap_err();
    assert_eq!(
        *asked.lock().unwrap(),
        [
            ("Écrire .mcp.json (peut lancer des commandes)".to_string(), false),
            ("Écrire .git/config (peut lancer des commandes)".to_string(), false),
            ("Écrire b.json".to_string(), true),
        ]
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn a_design_frame_is_drawn_then_edited_and_the_canvas_follows() {
    let (ctx, signals, dir) = tool_ctx(temp_state(false), "full");
    let tools = with_extensions(&ctx, tools::specs(true), false);
    assert!(tools.iter().any(|t| t["function"]["name"] == "canvas_frame"));
    let research = with_extensions(&ctx, tools::read_only_specs(), true);
    assert!(!research.iter().any(|t| t["function"]["name"] == "canvas_frame"), "pas pour la recherche");

    let text = call(&ctx, "canvas_frame", json!({ "id": "home", "html": "<h1>Accueil</h1>", "width": 390 })).await.unwrap();
    assert!(text.contains("design/main/home.html") && text.contains("http://127.0.0.1:"), "{text}");
    // Modifiable tout de suite avec edit_file, sans relecture.
    call(&ctx, "edit_file", json!({ "path": "design/main/home.html", "old_string": "Accueil", "new_string": "Bienvenue" })).await.unwrap();
    assert!(std::fs::read_to_string(dir.join("design/main/home.html")).unwrap().contains("Bienvenue"));
    let expected = format!("canvas:{}", ctx.session_id);
    assert_eq!(signals.lock().unwrap().iter().filter(|s| **s == expected).count(), 2, "dessiné puis modifié");
    std::fs::remove_dir_all(&dir).ok();
}

/// Un cadre regardé avec le vrai navigateur du poste, servi par le serveur des canevas :
/// `cargo test real_browser -- --ignored --nocapture`
#[tokio::test]
#[ignore]
async fn real_browser_looks_at_a_design_frame_with_its_styles() {
    let (ctx, _, dir) = tool_ctx(temp_state(false), "full");
    call(&ctx, "canvas_frame", json!({ "id": "home", "html": "<h1 class=\"big\">Accueil</h1>", "width": 390, "height": 600 }))
        .await
        .unwrap();
    std::fs::write(dir.join("design/main/styles.css"), ".big { font-size: 64px }").unwrap();
    let call = ToolCall { id: "c".into(), name: "canvas_look".into(), arguments: json!({ "id": "home" }).to_string() };
    let out = run_tool(&ctx, None, &call, None, PlanPolicy::Keep).await.unwrap();
    println!("{}", out.text);
    assert!(out.text.contains("Accueil"), "{}", out.text);
    assert_eq!(out.images.len(), 1, "la capture est gardée");
    ctx.state.browsers.close_all();
    std::fs::remove_dir_all(&dir).ok();
}

// --- Plusieurs clients : file d'attente, session relue en plein tour ---

/// Un projet et sa session, avec ce modèle et ce mode, comme dans l'app.
fn app_with(mock: &MockLlm, mode: &str) -> (Arc<AppState>, String, PathBuf) {
    let state = temp_state(false);
    let dir = state.data_dir.clone();
    let project = state.store.add_project(dir.to_str().unwrap()).unwrap();
    let session = state.store.create_session(&project.id).unwrap();
    let settings = Settings { permission_mode: mode.into(), ..Settings::single("openai", &mock.url, "mock", 32768) };
    state.store.save_settings(&settings).unwrap();
    (Arc::new(state), session.id, dir)
}

async fn until(what: &str, ready: impl Fn() -> bool) {
    for _ in 0..1000 {
        if ready() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    panic!("jamais arrivé : {what}");
}

/// Tous les événements d'agent de l'app, tels qu'un client les reçoit.
fn watch(state: &AppState) -> (crate::feed::Subscription, Arc<Mutex<Vec<AgentEvent>>>) {
    let seen: Arc<Mutex<Vec<AgentEvent>>> = Arc::default();
    let sink = seen.clone();
    let sub = state.feed.subscribe(Box::new(move |e| {
        if let crate::feed::Happening::Agent(env) = &e.what {
            sink.lock().unwrap().push(env.event.clone());
        }
    }));
    (sub, seen)
}

#[tokio::test(flavor = "multi_thread")]
/// Envoyés pendant le tour, les messages sont lus à l'étape suivante : le modèle en tient compte
/// sans attendre la fin du tour.
async fn messages_sent_during_a_turn_are_read_at_its_next_step() {
    let mock = MockLlm::start(|_req, n| if n == 0 { Reply::call("bash", json!({"command": "true"})) } else { Reply::text("Fait.") }).await;
    let (state, id, dir) = app_with(&mock, "manual");
    let (_link, seen) = watch(&state);
    let from = |text: &str, sent: &str| Draft { sent_id: Some(sent.into()), ..text.into() };
    assert!(crate::runner::send(&state, &id, from("Lance true.", "a1")).unwrap());
    until("demande d'accord", || !state.feed.asks(&id).is_empty()).await;

    // Deux clients écrivent pendant le tour ; un message annulé ne part pas.
    assert!(!crate::runner::send(&state, &id, from("oubli", "a2")).unwrap());
    crate::runner::cancel_queued(&state, &id);
    assert!(!crate::runner::send(&state, &id, from("Puis ceci.", "a3")).unwrap());
    assert!(!crate::runner::send(&state, &id, from("Et cela.", "b1")).unwrap());
    assert_eq!(state.session(&id, |s| s.queued.clone()).unwrap().text, "Puis ceci.\n\nEt cela.");

    // Deux réponses à la même demande : la première compte, la seconde ne trouve plus rien.
    let request = state.feed.asks(&id).remove(0);
    let answer = |verdict: Verdict| match state.pending.lock().unwrap().remove(&request) {
        Some(tx) => tx.send(Decision::from_user(verdict)).is_ok(),
        None => false,
    };
    assert!(answer(Verdict::Allow));
    assert!(!answer(Verdict::Deny));

    let ends = || seen.lock().unwrap().iter().filter(|e| matches!(e, AgentEvent::TurnEnd { .. })).count();
    until("fin du tour", || ends() == 1 && !state.is_running(&id)).await;
    // Le modèle les reçoit juste après le résultat de l'outil, avec la mention qu'ils sont arrivés en route.
    let reqs = mock.requests.lock().unwrap().clone();
    assert_eq!(reqs.len(), 2, "un seul tour");
    let last = reqs[1]["messages"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["role"], "user");
    assert!(
        last["content"].as_str().unwrap().starts_with("Puis ceci.\n\nEt cela.\n\n[Willy] The user sent this while you were working"),
        "{last}"
    );
    assert!(state.session(&id, |s| s.queued.is_none()));
    let asked: Vec<String> =
        state.store.all_messages(&id).unwrap().into_iter().filter(|m| m.message.role == "user").map(|m| m.message.content).collect();
    assert_eq!(asked, ["Lance true.", "Puis ceci.\n\nEt cela."]);
    let seen = seen.lock().unwrap();
    let said: Vec<(&str, Option<&str>)> = seen
        .iter()
        .filter_map(|e| match e {
            AgentEvent::UserMessage { text, sent_id, .. } => Some((text.as_str(), sent_id.as_deref())),
            _ => None,
        })
        .collect();
    assert_eq!(said, [("Lance true.", Some("a1")), ("Puis ceci.\n\nEt cela.", None)]);
    let ended: Vec<(Outcome, bool)> =
        seen.iter().filter_map(|e| if let AgentEvent::TurnEnd { outcome, next } = e { Some((*outcome, *next)) } else { None }).collect();
    assert_eq!(ended, [(Outcome::Done, false)]);
    let queued: Vec<bool> =
        seen.iter().filter_map(|e| if let AgentEvent::Queued { message } = e { Some(message.is_some()) } else { None }).collect();
    assert_eq!(queued.last(), Some(&false), "la file se vide à l'écran : {queued:?}");
    assert!(seen.iter().any(|e| matches!(e, AgentEvent::PermissionResolved { allowed: true, .. })));
    std::fs::remove_dir_all(&dir).ok();
}

/// Le modèle a disparu des réglages pendant le tour : le message en attente n'est pas perdu.
#[tokio::test(flavor = "multi_thread")]
async fn a_waiting_message_that_cannot_leave_stays_in_the_thread_with_the_reason() {
    let mock = MockLlm::start(|_req, n| if n == 0 { Reply::call("bash", json!({"command": "true"})) } else { Reply::text("Fait.") }).await;
    let (state, id, dir) = app_with(&mock, "manual");
    let (_link, seen) = watch(&state);
    crate::runner::send(&state, &id, "Lance true.".into()).unwrap();
    until("demande d'accord", || !state.feed.asks(&id).is_empty()).await;
    crate::runner::send(&state, &id, "Et après ?".into()).unwrap();
    let mut settings = state.store.settings().unwrap();
    settings.roles.main.model.clear();
    state.store.save_settings(&settings).unwrap();
    state.cancel(&id);
    until("échec annoncé", || matches!(seen.lock().unwrap().last(), Some(AgentEvent::TurnEnd { outcome: Outcome::Failed, next: false })))
        .await;
    let seen = seen.lock().unwrap();
    assert!(seen.iter().any(|e| matches!(e, AgentEvent::TurnEnd { outcome: Outcome::Stopped, next: true })));
    assert!(seen.iter().any(|e| matches!(e, AgentEvent::UserMessage { text, .. } if text == "Et après ?")));
    assert!(seen.iter().any(|e| matches!(e, AgentEvent::Error { message } if message.contains("Aucun modèle choisi"))));
    assert!(!state.is_running(&id));
    std::fs::remove_dir_all(&dir).ok();
}

// --- Plusieurs bots dans une session (voir `rounds.rs`) ---

/// Une session menée par Zabrico où Deux, un autre bot à modèle, est invité.
fn two_bots(mock: &MockLlm) -> (Arc<AppState>, String, PathBuf) {
    two_bots_in(mock, "full")
}

fn two_bots_in(mock: &MockLlm, mode: &str) -> (Arc<AppState>, String, PathBuf) {
    let (state, id, dir) = app_with(mock, mode);
    let mut settings = state.store.settings().unwrap();
    settings.bots.push(crate::bots::Bot { id: "deux".into(), name: "Deux".into(), ..crate::bots::presets().remove(0) });
    state.store.save_settings(&settings).unwrap();
    state.store.invite(&id, "deux").unwrap();
    (state, id, dir)
}

/// Le bot à qui cette requête s'adresse, et les messages qu'elle porte.
fn speaker(req: &Value) -> String {
    let system = req["messages"][0]["content"].as_str().unwrap();
    system.strip_prefix("You are ").and_then(|s| s.split(',').next()).unwrap_or_default().to_string()
}

fn last_heard(req: &Value) -> String {
    req["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().to_string()
}

/// Qui a dit quoi, d'après la base.
fn said(state: &AppState, id: &str) -> Vec<String> {
    let name = |m: &Message| m.bot.clone().unwrap_or_else(|| "user".into());
    state
        .store
        .all_messages(id)
        .unwrap()
        .iter()
        .filter(|m| m.message.role != "tool" && !m.message.content.is_empty())
        .map(|m| format!("{}: {}", name(&m.message), m.message.content))
        .collect()
}

/// Le bot cité répond, sans pouvoir écrire ; celui qu'il appelle dans sa réponse finale parle
/// ensuite, sans nouveau message de l'utilisateur. Le fil dit qui a dit quoi.
#[tokio::test(flavor = "multi_thread")]
async fn a_cited_bot_answers_without_writing_and_calls_another() {
    let mock = MockLlm::start(|req, _| match speaker(req).as_str() {
        "Deux" if last_heard(req).contains("a le clavier") => Reply::text("Il faut écrire a.txt. @Zabrico, tu peux ?"),
        "Deux" => Reply { content: "Je préviens @Zabrico.".into(), ..Reply::call("write_file", json!({"path": "a.txt", "content": "x"})) },
        _ => Reply::text("C'est noté."),
    })
    .await;
    let (state, id, dir) = two_bots(&mock);
    let (_link, seen) = watch(&state);
    crate::runner::send(&state, &id, "@deux corrige".into()).unwrap();
    let ends = || seen.lock().unwrap().iter().filter(|e| matches!(e, AgentEvent::TurnEnd { .. })).count();
    until("deux tours", || ends() == 2 && !state.is_running(&id)).await;

    assert!(!dir.join("a.txt").exists(), "un bot sans clavier a écrit");
    assert_eq!(
        said(&state, &id),
        ["user: @deux corrige", "deux: Je préviens @Zabrico.", "deux: Il faut écrire a.txt. @Zabrico, tu peux ?", "zabrico: C'est noté."]
    );
    let requests = mock.requests.lock().unwrap().clone();
    let tools = |req: &Value| {
        req["tools"].as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    for missing in ["write_file", "edit_file", "bash", "todo_write", "task"] {
        assert!(!tools(&requests[0]).iter().any(|t| t == missing), "{missing}");
        assert!(tools(requests.last().unwrap()).iter().any(|t| t == missing), "{missing}");
    }
    let told = |req: &Value| req["messages"][0]["content"].as_str().unwrap().to_string();
    assert!(told(&requests[0]).contains("Zabrico holds the keyboard"));
    assert!(told(requests.last().unwrap()).contains("You hold the keyboard"));
    let heard = last_heard(requests.last().unwrap());
    for expected in ["User: @deux corrige", "Deux: Il faut écrire a.txt.", "→ write_file a.txt (failed)", "Deux called you"] {
        assert!(heard.contains(expected), "il manque « {expected} » dans :\n{heard}");
    }
    let seen = seen.lock().unwrap();
    let ended: Vec<bool> = seen.iter().filter_map(|e| if let AgentEvent::TurnEnd { next, .. } = e { Some(*next) } else { None }).collect();
    assert_eq!(ended, [true, false]);
    assert!(seen.iter().any(|e| matches!(e, AgentEvent::Round { queue, used: 1, max: 6 } if queue.is_empty())), "{seen:#?}");
    std::fs::remove_dir_all(&dir).ok();
}

/// Ce qu'un bot a déjà lu ne change pas au tour suivant : le serveur retrouve son cache, outils et
/// consignes compris, même quand un autre bot a parlé entre-temps.
#[tokio::test(flavor = "multi_thread")]
async fn a_bot_rereads_the_same_beginning_at_every_turn() {
    let mock = MockLlm::start(|req, _| Reply::text(if speaker(req) == "Deux" { "Vu. @Zabrico ?" } else { "Bien." })).await;
    let (state, id, dir) = two_bots(&mock);
    for text in ["Bonjour", "@Deux relis", "@Zabrico et @Deux, encore", "Merci"] {
        let before = state.store.all_messages(&id).unwrap().len();
        crate::runner::send(&state, &id, text.into()).unwrap();
        let idle = || !state.session(&id, |s| s.is_busy());
        until(text, || idle() && state.store.all_messages(&id).unwrap().len() > before + 1).await;
    }
    let requests = mock.requests.lock().unwrap().clone();
    let own: Vec<&Value> = requests.iter().filter(|r| speaker(r) == "Zabrico").collect();
    assert!(own.len() >= 4, "{}", own.len());
    for pair in own.windows(2) {
        let [before, after] = [0, 1].map(|i| pair[i]["messages"].as_array().unwrap());
        assert_eq!(before[..], after[..before.len()]);
        assert_eq!(pair[0]["tools"], pair[1]["tools"]);
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// L'utilisateur écrit à un bot juste entre deux tours, alors que c'était à lui de parler : il répond
/// une fois, pas deux.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_between_two_turns_does_not_make_a_bot_speak_twice() {
    let mock = MockLlm::start(|_, _| Reply::text("Bien.")).await;
    let (state, id, dir) = two_bots(&mock);
    let called = rounds::Call { bot: crate::bots::ZABRICO.into(), by: rounds::By::Bot("deux".into()) };
    state.session(&id, |s| s.round.queue.push_back(called.clone()));
    crate::runner::send(&state, &id, "@Zabrico alors ?".into()).unwrap();
    crate::runner::next_bot(&state, &id, Some(called.clone()));
    until("le tour", || !state.is_running(&id)).await;
    // Même si la file n'est reprise qu'une fois ce tour terminé.
    crate::runner::next_bot(&state, &id, Some(called));
    assert!(!state.is_running(&id));
    assert_eq!(said(&state, &id), ["user: @Zabrico alors ?", "zabrico: Bien."]);
    std::fs::remove_dir_all(&dir).ok();
}

/// Deux bots qui se renvoient la balle s'arrêtent au plafond, et le fil le dit.
#[tokio::test(flavor = "multi_thread")]
async fn bots_calling_each_other_stop_at_the_cap() {
    let mock = MockLlm::start(|req, _| Reply::text(if speaker(req) == "Deux" { "À toi @Zabrico" } else { "À toi @Deux" })).await;
    let (state, id, dir) = two_bots(&mock);
    let mut settings = state.store.settings().unwrap();
    settings.bot_replies = 3;
    state.store.save_settings(&settings).unwrap();
    let (_link, seen) = watch(&state);
    let capped = || {
        seen.lock()
            .unwrap()
            .iter()
            .filter(|e| matches!(e, AgentEvent::Notice { message } if message.contains("déjà répondu 3 fois")))
            .count()
    };
    crate::runner::send(&state, &id, "@tous".into()).unwrap();
    until("plafond", || capped() == 1 && !state.is_running(&id)).await;
    // Zabrico répond, puis Deux (cité, et qui attendait déjà), puis trois appels de plus.
    assert_eq!(said(&state, &id).len(), 1 + 5);
    // Un message de l'utilisateur relance le compte.
    crate::runner::send(&state, &id, "Encore".into()).unwrap();
    until("plafond, encore", || capped() == 2 && !state.is_running(&id)).await;
    assert_eq!(said(&state, &id).len(), 6 + 1 + 4);
    std::fs::remove_dir_all(&dir).ok();
}

/// Arrêter le tour coupe toute la file ; un bot cité qui n'est pas là est signalé.
#[tokio::test(flavor = "multi_thread")]
async fn stopping_a_turn_silences_the_waiting_bots() {
    let mock = MockLlm::start(|_, n| if n == 0 { Reply::call("bash", json!({"command": "sleep 30"})) } else { Reply::text("Fait.") }).await;
    let (state, id, dir) = two_bots(&mock);
    let (_link, seen) = watch(&state);
    crate::runner::send(&state, &id, "@Zabrico @Deux et @Léza".into()).unwrap();
    until("la file", || seen.lock().unwrap().iter().any(|e| matches!(e, AgentEvent::Round { queue, used: 0, .. } if queue == &["deux"])))
        .await;
    until("la commande", || seen.lock().unwrap().iter().any(|e| matches!(e, AgentEvent::ToolCall { .. }))).await;
    crate::runner::cancel(&state, &id);
    until("l'arrêt", || !state.is_running(&id)).await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(!state.is_running(&id));
    let seen = seen.lock().unwrap();
    assert!(matches!(seen.last(), Some(AgentEvent::TurnEnd { outcome: Outcome::Stopped, next: false })), "{seen:#?}");
    assert!(seen.iter().any(|e| matches!(e, AgentEvent::Notice { message } if message.starts_with("Léza n'est pas là"))), "{seen:#?}");
    std::fs::remove_dir_all(&dir).ok();
}

/// Relancer les mêmes tests après une correction n'est pas tourner en rond ; refaire le même appel pour le même
/// résultat, si.
#[test]
fn a_repeated_call_only_counts_when_nothing_has_changed() {
    use step_loop::{call_key, note_result};
    let call = |name: &str, args: Value| ToolCall { id: "c".into(), name: name.into(), arguments: args.to_string() };
    let (tests, edit) = (call("bash", json!({ "command": "cargo test" })), call("edit_file", json!({ "path": "a.rs" })));
    let times = |seen: &HashMap<String, (u64, usize)>, c: &ToolCall| seen.get(&call_key(c)).map_or(0, |s| s.1);
    let mut seen = HashMap::new();
    note_result(&mut seen, &tests, 1, false);
    note_result(&mut seen, &tests, 1, false);
    assert_eq!(times(&seen, &tests), 2);
    note_result(&mut seen, &tests, 2, false);
    assert_eq!(times(&seen, &tests), 1, "un autre résultat");
    note_result(&mut seen, &edit, 3, true);
    assert_eq!(times(&seen, &tests), 1, "une écriture ratée ne change rien");
    note_result(&mut seen, &edit, 4, false);
    assert_eq!((times(&seen, &tests), times(&seen, &edit)), (0, 1));
}

/// Une correction lue pendant le tour compte dans la demande que le plan et la vérification suivent.
#[test]
fn the_request_of_a_turn_includes_what_was_added_on_the_way() {
    let added = ["Seulement le dossier api.".to_string(), " ".to_string()];
    assert_eq!(request_of_turn("Lance tous les tests.", &added), "Lance tous les tests.\n\nSeulement le dossier api.");
}

/// Un message écrit pendant le tour de Zabrico qui cite Deux ne lui est pas lu en route : il attend la
/// fin du tour, puis Deux le reçoit.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_for_another_bot_is_not_read_by_the_one_working() {
    let mock = MockLlm::start(|req, _| match speaker(req).as_str() {
        "Deux" => Reply::text("Moi aussi."),
        _ if req["messages"].as_array().unwrap().iter().any(|m| m["role"] == "tool") => Reply::text("Fait."),
        _ => Reply::call("bash", json!({"command": "true"})),
    })
    .await;
    let (state, id, dir) = two_bots_in(&mock, "manual");
    let (_link, seen) = watch(&state);
    crate::runner::send(&state, &id, "Lance true.".into()).unwrap();
    until("demande d'accord", || !state.feed.asks(&id).is_empty()).await;
    assert!(!crate::runner::send(&state, &id, "@deux et toi ?".into()).unwrap());
    let request = state.feed.asks(&id).remove(0);
    let _ = state.pending.lock().unwrap().remove(&request).unwrap().send(Decision::from_user(Verdict::Allow));
    let ends = || seen.lock().unwrap().iter().filter(|e| matches!(e, AgentEvent::TurnEnd { .. })).count();
    until("deux tours", || ends() == 2 && !state.is_running(&id)).await;

    let requests = mock.requests.lock().unwrap().clone();
    let heard = |who: &str| requests.iter().filter(|r| speaker(r) == who).any(|r| r.to_string().contains("et toi ?"));
    assert!(!heard("Zabrico"), "Zabrico a lu un message pour Deux");
    assert!(heard("Deux"));
    std::fs::remove_dir_all(&dir).ok();
}

/// Une session commencée sans dossier travaille dans celui que Willy lui a créé : ce qu'un bot y
/// écrit y reste, rangée ensuite dans Dossiers comme avant.
#[tokio::test]
async fn a_session_without_a_folder_writes_in_the_one_willy_made_for_it() {
    let script = |req: &Value, _n: usize| -> Reply {
        let done = req["messages"].as_array().unwrap().iter().any(|m| m["role"] == "tool");
        if done { Reply::text("C'est écrit.") } else { Reply::call("write_file", json!({"path": "idee.md", "content": "# Une idée\n"})) }
    };
    let mock = MockLlm::start(script).await;
    let dir = crate::testing::temp_dir();
    let store = Store::open(&dir.join("test.db")).unwrap();
    let settings = Settings::single("openai", &mock.url, "mock", 32768);
    store.save_settings(&settings).unwrap();
    let state = Arc::new(AppState::new(store, dir.clone()));
    let session = crate::runner::create_loose_session(&state).unwrap();
    let root = state.store.session_root(&session.id).unwrap();
    assert!(root.starts_with(dir.join("Sessions")), "{}", root.display());
    let ctx = Ctx {
        emitter: Arc::new(|_| {}),
        state: state.clone(),
        session_id: session.id.clone(),
        bot: crate::bots::ZABRICO.into(),
        writes: true,
        root: root.clone(),
        settings,
        cancel: CancellationToken::new(),
    };
    run_turn(ctx, "Note une idée.".into(), vec![]).await;

    assert_eq!(std::fs::read_to_string(root.join("idee.md")).unwrap(), "# Une idée\n");
    assert!(crate::runner::create_session(&state, &session.project_id, false).await.is_err(), "une seule session par dossier créé");
    assert!(crate::room::open(&state, &session.project_id).is_err(), "pas de salon sans dossier");
    let kept = state.store.keep_loose_project(&session.project_id).unwrap();
    assert_eq!(PathBuf::from(&kept.path), root);
    crate::runner::create_session(&state, &kept.id, false).await.unwrap();
    std::fs::remove_dir_all(&dir).ok();
}
