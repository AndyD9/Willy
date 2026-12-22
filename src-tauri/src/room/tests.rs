use super::*;
use crate::bots::ZABRICO;
use crate::mock_llm::{MockLlm, Reply};
use crate::store::Store;
use crate::worktree::git;
use std::time::Duration;

const ZANDOLI: &str = "zandoli";

/// Un projet sous git, et deux bots à modèle : Zabrico, qui écrit, et Zandoli.
struct Fixture {
    tmp: PathBuf,
    state: Arc<AppState>,
    project: String,
}

impl Fixture {
    fn new(url: &str) -> Self {
        Self::with(Settings::single("openai", url, "mock", 32768))
    }

    fn with(mut settings: Settings) -> Self {
        let tmp = crate::testing::temp_dir();
        let repo = tmp.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["config", "user.email", "test@example.com"],
            &["config", "user.name", "Test"],
            &["commit", "-q", "--allow-empty", "-m", "init"],
        ] {
            git(&repo, args).unwrap();
        }
        settings.permission_mode = "full".into();
        // Les bots en CLI dépendent de ce qui est installé sur le poste.
        settings.bots.iter_mut().for_each(|b| b.retired = b.cli().is_some());
        let store = Store::open(&tmp.join("t.db")).unwrap();
        store.save_settings(&settings).unwrap();
        let project = store.add_project(repo.to_str().unwrap()).unwrap().id;
        Fixture { state: Arc::new(AppState::new(store, tmp.clone())), tmp, project }
    }

    /// Attend que ceci soit vrai : les tours et les nouvelles se suivent sans qu'on les appelle.
    async fn until(&self, what: &str, done: impl Fn(&AppState) -> bool) {
        for _ in 0..1000 {
            if done(&self.state) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{what} : toujours pas");
    }

    async fn idle(&self, session: &str) {
        self.until("la fin du tour", |s| !s.session(session, |s| s.is_busy())).await
    }

    fn said(&self, session: &str) -> Vec<Message> {
        self.state.store.all_messages(session).unwrap().into_iter().map(|m| m.message).collect()
    }

    fn offer(&self, room: &str, mut args: Value) -> Result<Proposal> {
        crate::tools::validate_args(PROPOSE, &mut args)?;
        let text = propose(&self.state, room, ZABRICO, &args)?;
        let id = text.strip_prefix("[proposal ").and_then(|t| t.split(']').next()).expect(&text);
        self.state.store.proposal(id)
    }
}

/// Le superviseur.
impl Fixture {
    /// Un salon dont Zabrico est le superviseur.
    fn overseen(&self, answers: bool) -> String {
        let room = open(&self.state, &self.project).unwrap().id;
        overseer::appoint(&self.state, &room, Some(Overseer { bot: ZABRICO.into(), answers })).unwrap();
        room
    }

    async fn tool(&self, room: &str, name: &str, args: Value) -> Result<String> {
        call(&self.state, room, ZABRICO, name, &args).await
    }

    /// Les sessions du salon, dans l'ordre.
    fn launched(&self, room: &str) -> Vec<Session> {
        self.state
            .store
            .proposals(room)
            .unwrap()
            .iter()
            .filter_map(|p| p.session.as_ref())
            .map(|id| self.state.store.session(id).unwrap())
            .collect()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.tmp).ok();
    }
}

/// Dans le salon, le modèle propose ; dans la session, qui a de quoi écrire écrit, l'autre relit.
fn plays(req: &Value, _: usize) -> Reply {
    let has = |name: &str| req["tools"].as_array().into_iter().flatten().any(|t| t["function"]["name"] == name);
    let answered = req["messages"].as_array().unwrap().last().unwrap()["role"] == "tool";
    match (has(PROPOSE), has("write_file")) {
        (true, true) => panic!("un salon où l'on écrit"),
        (true, _) if !answered => Reply::call(
            PROPOSE,
            json!({"title": "Lire le CSV par morceaux", "task": "Écris lecture.py.", "keyboard": "zabrico", "reviewers": ["@Zandoli"]}),
        ),
        (true, _) => Reply::text("C'est proposé."),
        (_, true) if !answered => Reply::call("write_file", json!({"path": "lecture.py", "content": "pass\n"})),
        (_, true) => Reply::text("Écrit."),
        _ => Reply::text("Rien à redire."),
    }
}

/// Du salon à la session, et retour : un bot propose, rien ne part sans l'utilisateur, la session qu'il
/// lance écrit sur sa branche, l'autre bot relit, et le salon en reçoit des nouvelles.
#[tokio::test]
async fn a_session_is_offered_launched_and_reported() {
    let mock = MockLlm::start(plays).await;
    let f = Fixture::new(&mock.url);
    let store = &f.state.store;
    let room = open(&f.state, &f.project).unwrap();
    assert!(room.room && room.lead.as_deref() == Some(ZABRICO) && room.bots.contains(&ZANDOLI.to_string()), "{room:?}");
    assert_eq!(open(&f.state, &f.project).unwrap().id, room.id, "un seul salon par projet");

    runner::send(&f.state, &room.id, "Le fichier est trop gros, on fait quoi ?".into()).unwrap();
    f.idle(&room.id).await;
    let [offered] = &store.proposals(&room.id).unwrap()[..] else { panic!("pas de proposition") };
    let result = f.said(&room.id).into_iter().find(|m| m.role == "tool").unwrap();
    assert!(result.content.starts_with(&format!("[proposal {}]", offered.id)), "{}", result.content);
    assert_eq!(
        (offered.state, offered.plan.lead.as_str(), &offered.plan.reviewers[..]),
        (Choice::Open, ZABRICO, &[ZANDOLI.to_string()][..])
    );
    assert_eq!(store.sessions(&f.project).unwrap().len(), 1, "rien ne part tout seul");

    let plan = Plan { title: "Lecture par morceaux".into(), ..offered.plan.clone() };
    let session = launch(&f.state, &offered.id, Some(plan)).await.unwrap();
    assert!(launch(&f.state, &offered.id, None).await.is_err(), "une seule fois");
    assert!(session.branch.is_some() && session.title == "Lecture par morceaux" && !session.room);
    assert_eq!((session.lead.as_deref(), session.bots.join(" ")), (Some(ZABRICO), "zabrico zandoli".to_string()));
    f.until("des nouvelles", |s| s.store.all_messages(&room.id).unwrap().last().unwrap().message.report.is_some()).await;

    let said = f.said(&session.id);
    assert_eq!(said[0].content, "@Zabrico écrit, puis @Zandoli relit.\n\nÉcris lecture.py.");
    assert_eq!(
        said.iter().filter(|m| m.role == "assistant" && !m.content.is_empty()).map(|m| m.content.as_str()).collect::<Vec<_>>(),
        ["Écrit.", "Rien à redire."]
    );
    let news = f.said(&room.id).pop().unwrap();
    assert_eq!(news.report.as_ref(), Some(&offered.id));
    assert_eq!(
        news.content,
        "Lecture par morceaux\nTerminée par Zabrico, relue par Zandoli · 1 fichier modifié\n\nZabrico : Écrit.\n\nZandoli : Rien à redire."
    );
    let ended = store.proposal(&offered.id).unwrap();
    assert_eq!((ended.session.as_ref(), ended.outcome, ended.files), (Some(&session.id), Some(Outcome::Done), Some(1)));

    // L'utilisateur continue dans la session : le salon n'en répète pas la fin.
    runner::send(&f.state, &session.id, "Et les tests ?".into()).unwrap();
    f.idle(&session.id).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(f.said(&room.id).iter().filter(|m| m.report.is_some()).count(), 1);
}

/// Dans une session lancée du salon, le relecteur relit une fois : celui qui écrit corrige, et son rappel
/// pour faire approuver la correction ne relance pas la relecture. Un nouveau message, si.
#[tokio::test]
async fn a_launched_session_is_reviewed_once() {
    let mock = MockLlm::start(|req, _| {
        let writes = req["tools"].as_array().into_iter().flatten().any(|t| t["function"]["name"] == "write_file");
        let told = req["messages"][0]["content"].as_str().unwrap_or_default();
        match writes {
            true => {
                assert!(told.contains("without calling them back"), "{told}");
                Reply::text("Fait. @Zandoli, tu valides ?")
            }
            false => {
                assert!(told.contains("You review once"), "{told}");
                Reply::text("Il manque les tests. @Zabrico, ajoute-les.")
            }
        }
    })
    .await;
    let f = Fixture::new(&mock.url);
    let room = open(&f.state, &f.project).unwrap();
    let offered = f
        .offer(&room.id, json!({"title": "Lecture", "task": "Écris lecture.py.", "keyboard": "Zabrico", "reviewers": ["Zandoli"]}))
        .unwrap();
    let session = launch(&f.state, &offered.id, None).await.unwrap();
    let replies =
        |f: &Fixture| f.said(&session.id).into_iter().filter(|m| m.role == "assistant").map(|m| m.bot.unwrap()).collect::<Vec<_>>();
    f.until("la fin", |s| s.store.proposal(&offered.id).unwrap().outcome.is_some()).await;
    assert_eq!(replies(&f), [ZABRICO, ZANDOLI, ZABRICO]);

    runner::send(&f.state, &session.id, "@Zandoli relis encore.".into()).unwrap();
    f.idle(&session.id).await;
    assert_eq!(replies(&f)[3..], [ZANDOLI, ZABRICO]);
}

/// Des nouvelles arrivées pendant qu'un bot parle attendent la fin de son tour.
#[tokio::test]
async fn news_wait_until_nobody_speaks() {
    let f = Fixture::new("http://127.0.0.1:9");
    let room = open(&f.state, &f.project).unwrap().id;
    let p = f.offer(&room, json!({"title": "A", "task": "Fais."})).unwrap();
    f.state.session(&room, |s| s.running = Some(Default::default()));
    f.state.store.end_proposal(&p.id, Outcome::Failed, None, Some("A\nArrêtée sur une erreur")).unwrap();
    deliver(&f.state, &room).unwrap();
    assert!(f.said(&room).is_empty());
    f.state.session(&room, |s| s.running = None);
    settled(&f.state, &room, Outcome::Done);
    let [news] = &f.said(&room)[..] else { panic!() };
    assert_eq!(news.wire_content(), format!("{REPORT_TAG}\nA\nArrêtée sur une erreur"));
    // Willy quitté avant la fin de ce tour : elles entrent à l'ouverture du salon.
    f.state.store.end_proposal(&p.id, Outcome::Done, None, Some("A\nTerminée")).unwrap();
    open(&f.state, &f.project).unwrap();
    assert_eq!(f.said(&room).len(), 2);
}

#[tokio::test]
async fn an_offer_names_bots_that_can_do_the_work() {
    let f = Fixture::new("http://127.0.0.1:9");
    let room = open(&f.state, &f.project).unwrap().id;
    let refused = |args: Value| format!("{:#}", f.offer(&room, args).unwrap_err());
    let offer = |keyboard: &str, reviewers: &[&str]| json!({"title": "A", "task": "Fais.", "keyboard": keyboard, "reviewers": reviewers});
    assert!(refused(json!({"title": "A"})).contains("task"));
    assert!(refused(offer("Léza", &[])).contains("Available: Zabrico, Zandoli"), "retirée des réglages");
    assert!(refused(offer("", &["Zabrico"])).contains("qu'une fois"));
    let mut settings = f.state.store.settings().unwrap();
    settings.bots.iter_mut().find(|b| b.id == ZANDOLI).unwrap().engine =
        crate::bots::Engine::Model(Role { model: "muet".into(), tools: Some(false), ..Default::default() });
    f.state.store.save_settings(&settings).unwrap();
    assert!(refused(offer("Zandoli", &[])).contains("ne sait pas appeler d'outils"));
    assert!(f.offer(&room, offer("", &["Zandoli"])).is_ok(), "il peut relire ce qu'on lui montre");

    // Ignorée, elle ne compte plus parmi celles qui attendent.
    for _ in 1..MOST_OPEN {
        f.offer(&room, offer("", &[])).unwrap();
    }
    assert!(refused(offer("", &[])).contains("already wait"));
    let first = f.state.store.proposals(&room).unwrap().remove(0);
    assert_eq!(ignore(&f.state, &first.id).unwrap().state, Choice::Ignored);
    assert!(launch(&f.state, &first.id, None).await.is_err());
    assert!(f.offer(&room, offer("", &[])).is_ok());
    // Le fil ne parle d'aucune : un retour en arrière les oublie, sauf celle qui a sa réponse.
    f.state.rewound(&room);
    assert_eq!(f.state.store.proposals(&room).unwrap().iter().map(|p| &p.id).collect::<Vec<_>>(), [&first.id]);
}

/// Ce qui n'a de sens que dans une session est refusé, et chaque bot sait où il est.
#[tokio::test]
async fn a_room_is_for_talking() {
    let f = Fixture::new("http://127.0.0.1:9");
    let store = &f.state.store;
    let room = open(&f.state, &f.project).unwrap();
    assert!(refuse(&f.state, &room.id).is_err());
    let session = store.create_session(&f.project).unwrap();
    assert!(refuse(&f.state, &session.id).is_ok());
    assert!(open(&f.state, ASSISTANT_PROJECT).is_err());
    let settings = store.settings().unwrap();
    let told = crate::rounds::situation(&settings, &room, ZABRICO, false).unwrap();
    assert!(told.contains(PROPOSE) && told.contains("Zandoli") && !told.contains("keyboard"), "{told}");
    store.dismiss(&room.id, ZANDOLI).unwrap();
    let alone = crate::rounds::situation(&settings, &store.session(&room.id).unwrap(), ZABRICO, false).unwrap();
    assert!(alone.contains(PROPOSE) && !alone.contains("Zandoli"), "{alone}");
}

/// Un bot en CLI propose par le serveur du salon : l'adresse dans ses arguments, le jeton dans son
/// environnement seulement. Le faux CLI appelle le serveur avec curl, comme le ferait le vrai.
#[cfg(unix)]
#[tokio::test]
async fn a_cli_bot_offers_through_its_own_desk() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new("http://127.0.0.1:9");
    let cli = f.tmp.join("faux-cli");
    let script = r#"#!/bin/sh
here="$(dirname "$0")"
IFS= read -r heard
printf '%s' "$heard" > "$here/heard.log"
[ -n "$WILLY_ROOM_TOKEN" ] || { echo '{"type":"result","subtype":"success","is_error":false,"result":"ok"}'; exit; }
printf '%s\n' "$@" > "$here/args.log"
printf '%s' "$WILLY_ROOM_TOKEN" > "$here/token.log"
url="$(printf '%s\n' "$@" | sed -n 's/.*"url":"\([^"]*\)".*/\1/p')"
echo '{"type":"system","subtype":"init","session_id":"s","model":"faux"}'
echo '{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"mcp__salon__propose_session","input":{"title":"Tests"}}]},"parent_tool_use_id":null}'
curl -s -H "Authorization: Bearer $WILLY_ROOM_TOKEN" -d '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"propose_session","arguments":{"title":"Tests","task":"Écris les tests."}}}' "$url" > "$here/answer.log"
echo '{"type":"result","subtype":"success","is_error":false,"result":"ok"}'
"#;
    std::fs::write(&cli, script).unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let agent = ExternalAgent {
        id: "faux".into(),
        name: "Faux CLI".into(),
        command: cli.to_string_lossy().into(),
        chat: crate::agents::chat::CLAUDE.into(),
        ..Default::default()
    };
    let mut settings = f.state.store.settings().unwrap();
    settings.bots.push(Bot::for_agent(&agent));
    settings.agents.push(agent);
    f.state.store.save_settings(&settings).unwrap();
    let room = open(&f.state, &f.project).unwrap();
    assert!(room.bots.contains(&"faux".to_string()), "installé, donc prêt : {:?}", room.bots);
    f.state.store.set_lead(&room.id, "faux").unwrap();
    runner::send(&f.state, &room.id, "Il manque des tests.".into()).unwrap();
    f.idle(&room.id).await;

    let read = |name: &str| std::fs::read_to_string(f.tmp.join(name)).unwrap();
    let (args, token) = (read("args.log"), read("token.log"));
    assert!(!token.is_empty() && !args.contains(&token) && args.contains("Bearer ${WILLY_ROOM_TOKEN}"), "{args}");
    let [p] = &f.state.store.proposals(&room.id).unwrap()[..] else { panic!("{}", read("answer.log")) };
    assert_eq!((p.bot.as_str(), p.plan.task.as_str()), ("faux", "Écris les tests."));
    let call = f.said(&room.id).into_iter().find_map(|m| m.tool_calls.first().cloned()).unwrap();
    assert_eq!(call.name, PROPOSE, "le même nom que pour un bot à modèle");

    // Hors de son tour, avec un faux jeton ou une fois le salon supprimé : rien.
    let url = args.split("\"url\":\"").nth(1).unwrap().split('"').next().unwrap();
    let asks = async |token: &str| {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": PROPOSE, "arguments": {"title": "x", "task": "y"}}});
        reqwest::Client::new().post(url).bearer_auth(token).json(&body).send().await.unwrap()
    };
    // Nommé superviseur, il trouve d'autres outils au même endroit ; et une session menée par un CLI sait qui lui parle.
    let tools = async || -> String {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
        reqwest::Client::new().post(url).bearer_auth(&token).json(&body).send().await.unwrap().text().await.unwrap()
    };
    assert!(tools().await.contains(PROPOSE) && !tools().await.contains(overseer::START));
    overseer::appoint(&f.state, &room.id, Some(Overseer { bot: "faux".into(), answers: false })).unwrap();
    assert!(!tools().await.contains(PROPOSE) && tools().await.contains(overseer::START) && !tools().await.contains("answer_permission"));
    let start = json!({"title": "Tests", "task": "Écris les tests.", "keyboard": "Faux CLI", "questions": []});
    super::call(&f.state, &room.id, "faux", overseer::START, &start).await.unwrap();
    let session = f.launched(&room.id)[0].id.clone();
    f.until("la session", |s| !s.session(&session, |s| s.is_busy())).await;
    assert!(read("heard.log").contains("[Willy] Faux CLI supervises this session for the user, and writes:"), "{}", read("heard.log"));
    overseer::appoint(&f.state, &room.id, None).unwrap();
    f.idle(&room.id).await;

    let late: Value = asks(&token).await.json().await.unwrap();
    assert!(late["result"]["isError"] == true && late.to_string().contains("not your turn"), "{late}");
    assert_eq!(asks("autre").await.status(), 401);
    f.state.forget(&room.id);
    assert_eq!(asks(&token).await.status(), 401);
}

/// Le superviseur lance, se tait, est rappelé à la fin, renvoie au travail, puis conclut. L'utilisateur n'a
/// écrit qu'une fois.
#[tokio::test]
async fn an_overseer_follows_its_sessions_to_the_end() {
    let mock = MockLlm::start(|req, _| {
        let has = |name: &str| req["tools"].as_array().into_iter().flatten().any(|t| t["function"]["name"] == name);
        let messages = req["messages"].as_array().unwrap();
        let last = messages.last().unwrap();
        let text = last["content"].as_str().unwrap_or_default();
        if !has("write_file") {
            assert!(has(overseer::START) && !has(PROPOSE) && !has("answer_permission"), "ses outils, et pas ceux des autres");
            assert!(messages[0]["content"].as_str().unwrap().contains("The user made you the overseer"));
            return match (last["role"] == "tool", text.matches("finished").count()) {
                (true, _) => Reply::text("C'est parti."),
                (_, 0) => Reply::call(overseer::START, json!({"title": "Lecture", "task": "Écris lecture.py.", "questions": []})),
                // Rappelé deux fois : la première, il manque les tests.
                _ if text.contains("You have 4 starts") => {
                    Reply::call("message_session", json!({"session": "lecture", "message": "Il manque les tests."}))
                }
                _ => Reply::text("Tout est fait."),
            };
        }
        match last["role"] == "tool" {
            true => Reply::text("Fait."),
            false => Reply::call(
                "write_file",
                json!({"path": if text.contains("tests") { "tests.py" } else { "lecture.py" }, "content": "pass\n"}),
            ),
        }
    })
    .await;
    let f = Fixture::new(&mock.url);
    let room = f.overseen(false);
    runner::send(&f.state, &room, "Occupe-toi de la lecture.".into()).unwrap();
    f.until("sa conclusion", |s| s.store.all_messages(&room).unwrap().last().is_some_and(|m| m.message.content == "Tout est fait.")).await;

    let [session] = &f.launched(&room)[..] else { panic!("une seule session") };
    assert!(session.branch.is_some() && session.supervisor.as_deref() == Some("Zabrico"), "{session:?}");
    assert_eq!(session.permission_mode.as_deref(), Some("auto"), "jamais Complet, même si l'utilisateur travaille ainsi");
    assert_eq!(f.state.store.settings().unwrap().permission_mode, "full", "le sien ne change pas");
    let asked: Vec<_> = f.said(&session.id).into_iter().filter(|m| m.role == "user").map(|m| (m.origin.unwrap(), m.content)).collect();
    assert_eq!(
        asked,
        [("Zabrico".to_string(), "Écris lecture.py.".to_string()), ("Zabrico".to_string(), "Il manque les tests.".to_string())]
    );
    let reports: Vec<_> = f.said(&room).into_iter().filter(|m| m.report.is_some()).map(|m| m.content).collect();
    assert!(reports.len() == 2 && reports[1].contains("2 fichiers modifiés"), "chaque retour se dit : {reports:?}");
    assert_eq!(f.said(&room).iter().filter(|m| m.is_from_user()).count(), 1);
    assert_eq!(f.state.session(&room, |s| s.round.launched), 2);
}

/// Deux sessions à la fois, un nombre de lancements par message, et rien sans branche à soi : au-delà, il
/// propose, ou attend.
#[tokio::test]
async fn an_overseer_has_limits() {
    let mock = MockLlm::start(|_, _| Reply::text("Fini.")).await;
    let f = Fixture::new(&mock.url);
    let room = f.overseen(false);
    let mut settings = f.state.store.settings().unwrap();
    (settings.overseer_sessions, settings.overseer_launches) = (1, 2);
    f.state.store.save_settings(&settings).unwrap();
    let start = |title: &str| json!({"title": title, "task": "Fais.", "questions": []});

    assert!(f.tool(&room, overseer::START, start("A")).await.unwrap().contains("on branch"));
    let a = f.launched(&room)[0].id.clone();
    f.idle(&a).await;
    // Elle retravaille : pas de place pour une autre.
    f.state.session(&a, |s| s.running = Some(Default::default()));
    let full = format!("{:#}", f.tool(&room, overseer::START, start("B")).await.unwrap_err());
    assert!(full.contains("most allowed at a time"), "{full}");
    f.state.session(&a, |s| s.running = None);
    assert!(f.tool(&room, "message_session", json!({"session": a, "message": "Encore."})).await.unwrap().contains("back at work"));
    f.idle(&a).await;

    let over = f.tool(&room, overseer::START, start("C")).await.unwrap();
    assert!(over.contains("waits for them") && over.contains("Nothing has started"), "{over}");
    assert!(f.tool(&room, "message_session", json!({"session": a, "message": "Encore."})).await.is_err());
    assert_eq!((f.launched(&room).len(), f.state.store.proposals(&room).unwrap()[1].state), (1, Choice::Open));
    // Un message de l'utilisateur lui en redonne.
    f.idle(&room).await;
    runner::send(&f.state, &room, "Continue.".into()).unwrap();
    f.idle(&room).await;
    assert!(f.tool(&room, overseer::START, start("D")).await.unwrap().contains("on branch"));

    // Sans git, une session n'aurait pas sa propre branche : elle attend l'utilisateur.
    std::fs::remove_dir_all(f.repo().join(".git")).unwrap();
    let alone = f.tool(&room, overseer::START, start("E")).await.unwrap();
    assert!(alone.contains("no git repository of its own"), "{alone}");
    // Un sous-dossier d'un dépôt non plus : la copie serait celle du dépôt entier.
    let inner = f.repo().join("outil");
    std::fs::create_dir_all(&inner).unwrap();
    git(&f.repo(), &["init", "-q"]).unwrap();
    let inner = f.state.store.add_project(inner.to_str().unwrap()).unwrap();
    assert!(!inner.is_git && f.state.store.project(&f.project).unwrap().is_git);
    assert!(runner::create_session(&f.state, &inner.id, true).await.unwrap_err().to_string().contains("son propre dépôt"));
}

/// Ce que l'utilisateur n'a pas décidé lui est demandé, et rien ne part avant sa réponse, même si le
/// superviseur retire ses questions entre-temps.
#[tokio::test]
async fn an_overseer_asks_before_it_starts() {
    let mock = MockLlm::start(|_, _| Reply::text("Fini.")).await;
    let f = Fixture::new(&mock.url);
    let room = f.overseen(false);
    let start = async |questions: Value| {
        f.tool(&room, overseer::START, json!({"title": "Météo", "task": "Fais.", "questions": questions})).await.unwrap()
    };

    let missing = f.tool(&room, overseer::START, json!({"title": "Météo", "task": "Fais."})).await.unwrap_err().to_string();
    assert!(missing.contains("questions"), "il doit dire ce qui n'est pas décidé : {missing}");
    let asked = start(json!(["Quelles données ?", " "])).await;
    assert!(asked.contains("Nothing has started") && asked.ends_with("\n- Quelles données ?"), "{asked}");
    assert!(start(json!([])).await.contains("Nothing has started"), "retirer ses questions n'y répond pas");
    assert!(f.state.store.proposals(&room).unwrap().is_empty(), "pas même une proposition");
    assert_eq!(f.state.session(&room, |s| s.round.launched), 0, "ça ne compte pas comme un lancement");

    runner::send(&f.state, &room, "Des données simulées.".into()).unwrap();
    f.idle(&room).await;
    assert!(start(json!([])).await.contains("on branch"));
}

/// Le modèle choisi pour le salon compte, pas celui des réglages, qui ici ne sait pas appeler d'outils.
#[tokio::test]
async fn an_overseer_is_judged_on_the_model_it_has_in_the_room() {
    let mut settings = Settings::single("openai", "http://localhost:1", "bavard", 32768);
    settings.roles.main.tools = Some(false);
    let f = Fixture::with(settings);
    let room = open(&f.state, &f.project).unwrap().id;
    let appoint = || overseer::appoint(&f.state, &room, Some(Overseer { bot: ZABRICO.into(), answers: false }));
    assert!(appoint().unwrap_err().to_string().contains("ne sait pas appeler d'outils"));
    f.state.store.set_session_model(&room, ZABRICO, Some(&SessionModel { server: String::new(), model: "outillé".into() })).unwrap();
    appoint().unwrap();
}

/// L'utilisateur reprend une session, ou change de superviseur : celui-ci ne peut plus que la lire. Les
/// sessions du projet qui ne viennent pas du salon ne sont pas pour lui.
#[tokio::test]
async fn an_overseer_only_acts_on_its_own_sessions() {
    let mock = MockLlm::start(|_, _| Reply::text("Fini.")).await;
    let f = Fixture::new(&mock.url);
    let private = f.state.store.create_session(&f.project).unwrap().id;
    let room = f.overseen(false);
    f.tool(&room, overseer::START, json!({"title": "A", "task": "Fais.", "questions": []})).await.unwrap();
    let a = f.launched(&room)[0].id.clone();
    f.until("des nouvelles", |s| s.store.proposals(&room).unwrap()[0].outcome.is_some()).await;
    f.idle(&room).await;
    let refused = async |name: &str, session: &str| {
        format!("{:#}", f.tool(&room, name, json!({"session": session, "message": "x"})).await.unwrap_err())
    };
    assert!(refused("read_session", &private).await.contains("no session"));
    assert!(f.tool(&room, "list_sessions", json!({})).await.unwrap().starts_with(&format!("- {a} — \"A\" — Zabrico writes — finished")));

    crate::supervise::set_active(&f.state, &a, false).unwrap();
    assert!(refused("message_session", &a).await.contains("took this session back"));
    assert!(f.tool(&room, "read_session", json!({"session": "a"})).await.unwrap().contains("model (Zabrico): Fini."));
    crate::supervise::set_active(&f.state, &a, true).unwrap();
    assert!(f.tool(&room, "stop_session", json!({"session": a})).await.is_ok());

    // L'utilisateur l'arrête : le salon l'apprend, mais lui n'est pas rappelé.
    settled(&f.state, &a, Outcome::Stopped);
    f.until("la nouvelle", |s| s.store.all_messages(&room).unwrap().last().unwrap().message.content.contains("Interrompue")).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!f.state.session(&room, |s| s.is_busy()) && f.said(&room).last().unwrap().report.is_some());

    // Un autre superviseur : Zabrico redevient un bot comme les autres.
    overseer::appoint(&f.state, &room, Some(Overseer { bot: ZANDOLI.into(), answers: false })).unwrap();
    assert!(f.state.store.session(&a).unwrap().supervision_off);
    assert!(
        f.tool(&room, overseer::START, json!({"title": "B", "task": "Fais.", "questions": []}))
            .await
            .unwrap_err()
            .to_string()
            .contains("unknown tool")
    );
    assert!(f.tool(&room, PROPOSE, json!({"title": "B", "task": "Fais."})).await.is_ok());
    // Parti du salon, plus personne ne supervise.
    f.state.store.dismiss(&room, ZANDOLI).unwrap();
    assert!(overseer::current(&f.state, &room).is_none());
    assert!(overseer::appoint(&f.state, &room, Some(Overseer { bot: ZANDOLI.into(), answers: false })).is_err());
}

/// Les commandes d'une session attendent l'utilisateur, sauf s'il a laissé le superviseur répondre ; et une
/// fusion l'attend toujours.
#[tokio::test]
async fn an_overseer_answers_only_when_allowed() {
    let mock = MockLlm::start(|req, _| {
        let has = |name: &str| req["tools"].as_array().into_iter().flatten().any(|t| t["function"]["name"] == name);
        let last = req["messages"].as_array().unwrap().last().unwrap();
        let text = last["content"].as_str().unwrap_or_default();
        if has("write_file") {
            let command = if text.contains("Fusionne") { "cd .. && git merge main" } else { "echo ok" };
            return if last["role"] == "tool" { Reply::text("Fait.") } else { Reply::call("bash", json!({"command": command})) };
        }
        match text.split("- request ").nth(1) {
            Some(asked) if has("answer_permission") && !asked.contains("for the user to answer") => Reply::call(
                "answer_permission",
                json!({"session": "Essai", "request_id": asked.split(' ').next().unwrap(), "decision": "allow"}),
            ),
            _ => Reply::text("Noté."),
        }
    })
    .await;
    let f = Fixture::new(&mock.url);
    let room = f.overseen(false);
    f.tool(&room, overseer::START, json!({"title": "Essai", "task": "Lance-le.", "questions": []})).await.unwrap();
    let id = f.launched(&room)[0].id.clone();
    f.until("la demande", |s| !s.feed.asks(&id).is_empty()).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(f.said(&room).is_empty(), "il n'est pas dérangé pour ce qui n'est pas à lui");
    let request = f.state.feed.asks(&id)[0].clone();
    let answer = |request: &str| json!({"session": id, "request_id": request, "decision": "allow"});
    assert!(f.tool(&room, "answer_permission", answer(&request)).await.unwrap_err().to_string().contains("unknown tool"));
    assert!(f.state.answer(&request, crate::state::Decision::from_user(crate::state::Verdict::Allow)));
    f.idle(&id).await;

    overseer::appoint(&f.state, &room, Some(Overseer { bot: ZABRICO.into(), answers: true })).unwrap();
    f.tool(&room, "message_session", json!({"session": id, "message": "Encore une fois."})).await.unwrap();
    f.until("sa réponse", |s| s.store.all_messages(&room).unwrap().iter().any(|m| m.message.content == "Answered: allow.")).await;
    f.idle(&id).await;

    f.tool(&room, "message_session", json!({"session": id, "message": "Fusionne."})).await.unwrap();
    f.until("la fusion", |s| !s.feed.asks(&id).is_empty()).await;
    let merge = f.state.feed.asks(&id)[0].clone();
    assert!(f.tool(&room, "answer_permission", answer(&merge)).await.unwrap_err().to_string().contains("only the user"));
    f.idle(&room).await;
    assert_eq!(f.state.feed.asks(&id), [merge], "elle attend l'utilisateur");
    runner::cancel(&f.state, &id);
    f.idle(&id).await;
}

/// Pour les essais avec de vrais modèles : un fichier qui a un bug, et des tours qui durent.
impl Fixture {
    fn with_a_bug(settings: Settings) -> Self {
        let f = Self::with(settings);
        std::fs::write(f.repo().join("calc.py"), "def moyenne(valeurs):\n    return sum(valeurs) / (len(valeurs) - 1)\n").unwrap();
        git(&f.repo(), &["add", "."]).unwrap();
        git(&f.repo(), &["commit", "-q", "-m", "calc"]).unwrap();
        f
    }

    fn repo(&self) -> PathBuf {
        self.tmp.join("repo")
    }

    /// Attend que plus personne ne parle dans cette session, et montre ce qui s'y est dit depuis `from`.
    async fn settle(&self, session: &str, from: usize) {
        for _ in 0..1200 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if !self.state.session(session, |s| s.is_busy()) {
                for m in &self.said(session)[from..] {
                    let calls: Vec<String> = m.tool_calls.iter().map(|c| format!("{} {}", c.name, c.arguments)).collect();
                    println!("[{} {}] {} {}", m.role, m.bot.as_deref().unwrap_or_default(), clip(&m.content, 600), calls.join(" | "));
                }
                return;
            }
        }
        panic!("le tour ne finit pas");
    }

    /// Un message dans cette session, jusqu'à la dernière réponse.
    async fn ask(&self, session: &str, text: &str) {
        println!("\n>>> {text}");
        let from = self.said(session).len();
        runner::send(&self.state, session, text.into()).unwrap();
        self.settle(session, from).await;
    }

    /// Lance la session proposée, et attend que le salon en ait des nouvelles.
    async fn play(&self, offered: &Proposal) -> Proposal {
        println!("\n{offered:?}\n");
        let session = launch(&self.state, &offered.id, None).await.unwrap();
        self.settle(&session.id, 0).await;
        self.until("des nouvelles", |s| s.store.all_messages(&offered.room).unwrap().last().unwrap().message.report.is_some()).await;
        println!("\n{}", self.said(&offered.room).pop().unwrap().content);
        self.state.store.proposal(&offered.id).unwrap()
    }
}

/// Le même parcours avec le vrai modèle local (voir `test_settings`) : d'une plainte sur un fichier, il
/// doit tirer une session que des bots qui n'ont pas lu le salon savent faire.
/// `cargo test real_room -- --ignored --nocapture`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "vrai modèle"]
async fn real_room() {
    let f = Fixture::with_a_bug(test_settings());
    let store = &f.state.store;
    let room = open(&f.state, &f.project).unwrap().id;
    f.ask(&room, "moyenne([2, 4]) dans calc.py donne 6. Regarde pourquoi, et fais-le corriger ; Zandoli relira.").await;
    let offered = store.proposals(&room).unwrap().pop().expect("pas de proposition");
    assert!(git(&f.repo(), &["status", "--porcelain"]).unwrap().trim().is_empty(), "rien ne change depuis le salon");
    let played = f.play(&offered).await;
    assert_eq!(played.files, Some(1));
    let said = f.said(played.session.as_deref().unwrap());
    let reviews = said.iter().filter(|m| m.role == "assistant" && m.tool_calls.is_empty() && m.bot.as_deref() == Some(ZANDOLI)).count();
    assert_eq!(reviews, 1, "Zandoli relit une fois");
    // Le salon sait ce qui s'est fait.
    f.ask(&room, "C'est corrigé ? Réponds en une phrase.").await;
    assert_eq!(store.proposals(&room).unwrap().len(), 1, "il ne repropose pas un travail fait");
}

/// Le salon avec les bots en CLI, Léza sur Claude Code (petit modèle) et Pélikan sur Codex : chacun
/// propose une session par le serveur MCP, puis ils font celle de Léza. Sept messages courts environ, sur
/// les abonnements de l'utilisateur.
/// `cargo test real_bots_use_the_room -- --ignored --nocapture`
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "vrais Claude Code et Codex"]
async fn real_bots_use_the_room() {
    use crate::bots::{Engine, LEZA};
    const PELIKAN: &str = "pelikan";
    use crate::feed::Happening;
    use crate::state::{Decision, Verdict};

    let f = Fixture::with_a_bug(test_settings());
    let store = &f.state.store;
    let mut settings = store.settings().unwrap();
    settings.permission_mode = "auto".into();
    settings.bots.iter_mut().for_each(|b| b.retired = b.cli().is_none());
    settings.bots.iter_mut().find(|b| b.id == LEZA).unwrap().engine =
        Engine::Cli { agent: "claude".into(), model: std::env::var("WILLY_TEST_CLAUDE").unwrap_or_else(|_| "haiku".into()) };
    store.save_settings(&settings).unwrap();
    // Seuls passent Python et la lecture.
    let weak = Arc::downgrade(&f.state);
    let _watching = f.state.feed.subscribe(Box::new(move |e| {
        let Happening::Agent(env) = &e.what else { return };
        match &env.event {
            AgentEvent::Error { message } | AgentEvent::Notice { message } => println!("  [{:?}] ! {message}", env.bot),
            AgentEvent::PermissionRequest { request_id, detail, .. } => {
                let safe = ["python", "git diff", "git status", "git log", "cat ", "ls", "sed -n", "rg "];
                let allowed = safe.iter().any(|s| detail.trim().starts_with(s));
                println!("  [{:?}] demande : {detail} -> {allowed}", env.bot);
                let (state, id) = (weak.clone(), request_id.clone());
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(200));
                    if let Some(state) = state.upgrade() {
                        state.answer(&id, Decision::from_user(if allowed { Verdict::Allow } else { Verdict::Deny }));
                    }
                });
            }
            _ => {}
        }
    }));
    let room = open(&f.state, &f.project).unwrap().id;

    f.ask(
        &room,
        "@Léza moyenne([2, 4]) dans calc.py donne 6. Regarde pourquoi, et propose une session où tu corriges et où Pélikan relit.",
    )
    .await;
    let first = store.proposals(&room).unwrap().pop().expect("Léza n'a rien proposé");
    assert_eq!((first.bot.as_str(), first.plan.lead.as_str(), &first.plan.reviewers[..]), (LEZA, LEZA, &[PELIKAN.to_string()][..]));
    f.ask(&room, "@Pélikan il manque aussi une fonction mediane(valeurs) dans calc.py. Propose une session où tu l'écris seul.").await;
    let second = store.proposals(&room).unwrap().pop().unwrap();
    assert_eq!((second.bot.as_str(), second.plan.lead.as_str()), (PELIKAN, PELIKAN), "Pélikan n'a rien proposé");
    assert!(git(&f.repo(), &["status", "--porcelain"]).unwrap().trim().is_empty(), "rien ne change depuis le salon");

    let done = f.play(&first).await;
    assert_eq!((done.outcome, done.files), (Some(Outcome::Done), Some(1)));
    f.ask(&room, "@Pélikan sans lire de fichier : la moyenne est-elle corrigée ? Une phrase.").await;
    assert_eq!(store.proposals(&room).unwrap().len(), 2);
}

/// Le superviseur avec le vrai modèle local, devant une idée encore floue : il demande, et ne lance qu'après la réponse.
/// `cargo test real_overseer_asks -- --ignored --nocapture`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "vrai modèle"]
async fn real_overseer_asks() {
    let f = Fixture::with_a_bug(test_settings());
    let room = f.overseen(false);
    let says = async |text: &str, from: usize| {
        runner::send(&f.state, &room, text.into()).unwrap();
        f.settle(&room, from).await;
    };
    says("Yoooo, je cherche a créer une appli meteo en HTML/JS et qui a des animations en fonction de la méteo (pluie etc..)", 0).await;
    let said = f.said(&room);
    let last = said.last().unwrap();
    assert!(f.state.store.proposals(&room).unwrap().is_empty(), "rien ne part avant la réponse");
    assert!(last.role == "assistant" && last.content.contains('?'), "il demande : {}", last.content);
    says("Données simulées, un seul fichier index.html, style sobre, pluie soleil et neige. Le reste, choisis.", said.len()).await;
    assert_eq!(f.launched(&room).len(), 1, "il lance une fois qu'il sait");
    for session in f.launched(&room) {
        runner::cancel(&f.state, &session.id);
    }
}

/// Le superviseur avec le vrai modèle local : d'une seule demande, il lance, vérifie et rend compte.
/// `cargo test real_overseer -- --ignored --nocapture`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "vrai modèle"]
async fn real_overseer() {
    let f = Fixture::with_a_bug(test_settings());
    let room = f.overseen(true);
    runner::send(&f.state, &room, "moyenne([2, 4]) dans calc.py donne 6. Occupe-toi de la corriger, et vérifie que c'est bon.".into())
        .unwrap();
    // Plus rien ne bouge nulle part pendant quelques secondes : il a fini.
    let mut quiet = 0;
    while quiet < 10 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let busy = f.state.session(&room, |s| s.is_busy()) || f.launched(&room).iter().any(|s| f.state.session(&s.id, |s| s.is_busy()));
        quiet = if busy { 0 } else { quiet + 1 };
    }
    for session in f.launched(&room) {
        println!("\n=== {} ({:?})", session.title, session.permission_mode);
        f.settle(&session.id, 0).await;
    }
    println!("\n=== salon");
    f.settle(&room, 0).await;
    let said = f.said(&room);
    assert!(said.iter().any(|m| m.report.is_some()), "la session a fini");
    let last = said.last().unwrap();
    assert!(last.role == "assistant" && !last.content.trim().is_empty(), "il conclut");
    let first = &f.launched(&room)[0];
    let fixed = std::fs::read_to_string(PathBuf::from(first.worktree.as_ref().unwrap()).join("calc.py")).unwrap();
    assert!(!fixed.contains("- 1)"), "{fixed}");
    assert!(git(&f.repo(), &["status", "--porcelain"]).unwrap().trim().is_empty(), "rien ne change dans le projet");
}
