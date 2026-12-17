//! Un faux téléphone, relié pour de vrai à un Willy entier sur cette machine, sans réseau.

use super::*;
use crate::mock_llm::{MockLlm, Reply};
use crate::store::Store;
use crate::types::Settings;
use serde_json::{Value, json};
use willy_remote::iroh::{EndpointAddr, EndpointId};
use willy_remote::local_addr;
use willy_remote::phone::{Link as Call, LinkError, Shown, Watch};
use willy_remote::protocol::{Command, Position, Update};

struct Mac {
    state: Arc<AppState>,
    session: String,
    project: String,
    dir: std::path::PathBuf,
}

impl Drop for Mac {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

impl Mac {
    async fn new(mock: &MockLlm) -> Mac {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap().id;
        let session = store.create_session(&project).unwrap().id;
        let settings = Settings { permission_mode: "manual".into(), ..Settings::single("openai", &mock.url, "mock", 32768) };
        store.save_settings(&settings).unwrap();
        Mac { state: Arc::new(AppState::new(store, dir.clone())), session, project, dir }
    }

    async fn quiet() -> Mac {
        Mac::new(&MockLlm::start(|_, _| Reply::text("Fait.")).await).await
    }

    fn inner<R>(&self, f: impl FnOnce(&Inner) -> R) -> R {
        f(&self.state.remote.inner.lock().unwrap())
    }

    fn listening(&self) -> bool {
        self.inner(|i| i.endpoint.is_some())
    }

    fn addr(&self) -> EndpointAddr {
        self.inner(|i| local_addr(i.endpoint.as_ref().expect("rien n'écoute")))
    }

    /// Montre un QR code et rend ce qu'il dit.
    async fn invitation(&self) -> Invitation {
        invite(&self.state).await.unwrap().link.parse().unwrap()
    }

    /// Attend la question sur le Mac, et y répond.
    async fn say(&self, accept: bool) -> String {
        until("la question sur le Mac", || self.inner(|i| i.asking.is_some())).await;
        let asked = info(&self.state).unwrap().asking.unwrap();
        let mac = self.inner(|i| i.endpoint.as_ref().unwrap().id());
        assert_eq!(asked.number, check_number(&mac, &asked.key.parse().unwrap()), "le nombre que montre aussi le téléphone");
        answer(&self.state, &asked.key, accept);
        asked.name
    }

    /// Ajoute ce téléphone, jusqu'à la liaison ouverte.
    async fn add(&self, phone: &Phone) -> Call {
        let code = self.invitation().await.code;
        let (call, name) = tokio::join!(phone.open(self, Some(code)), self.say(true));
        assert_eq!(name, "iPhone de test");
        call.unwrap()
    }
}

/// Le téléphone : son point de liaison, donc sa clé.
struct Phone(Endpoint);

impl Phone {
    async fn new() -> Phone {
        Phone(bind(SecretKey::generate(), Reach::ThisMachine).await.unwrap())
    }

    fn key(&self) -> String {
        self.0.id().to_string()
    }

    async fn open(&self, mac: &Mac, code: Option<String>) -> Result<Call, LinkError> {
        Call::open(&self.0, mac.addr(), "iPhone de test", code).await
    }

    async fn refused(&self, mac: &Mac, code: Option<String>) -> Refusal {
        refusal(self.open(mac, code).await.err().expect("liaison acceptée"))
    }
}

fn refusal(e: LinkError) -> Refusal {
    match e {
        LinkError::Refused(why) => why,
        other => panic!("coupé sans raison : {other}"),
    }
}

async fn until(what: &str, ok: impl Fn() -> bool) {
    for _ in 0..1000 {
        if ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("jamais arrivé : {what}");
}

/// La suite du suivi, jusqu'à ce que `wanted` y trouve son compte ; rend aussi ce qui précède.
async fn read_until(watch: &mut Watch, wanted: impl Fn(&Update) -> bool) -> Vec<Update> {
    let mut seen = vec![];
    loop {
        let next = tokio::time::timeout(Duration::from_secs(10), watch.next()).await.expect("rien ne vient").unwrap();
        let done = wanted(&next);
        seen.push(next);
        if done {
            return seen;
        }
    }
}

fn events(updates: &[Update]) -> Vec<Value> {
    updates.iter().filter_map(|u| if let Update::Events { events, .. } = u { Some(events.clone()) } else { None }).flatten().collect()
}

fn has(update: &Update, kind: &str) -> bool {
    events(std::slice::from_ref(update)).iter().any(|e| e["event"]["type"] == kind)
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_listens_until_a_phone_is_added_nor_after_the_last_one_leaves() {
    let mac = Mac::quiet().await;
    apply(&mac.state).await;
    assert!(!mac.listening());
    mac.invitation().await;
    assert!(mac.listening());
    cancel_invite(&mac.state).await;
    assert!(!mac.listening(), "QR code refermé : plus rien n'écoute");

    let phone = Phone::new().await;
    let call = mac.add(&phone).await;
    assert!(mac.listening());
    assert_eq!(call.mac.willy, env!("CARGO_PKG_VERSION"));
    remove(&mac.state, &phone.key()).await.unwrap();
    assert!(!mac.listening());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_the_mac_does_not_know_is_refused() {
    let mac = Mac::quiet().await;
    let phone = Phone::new().await;
    let _call = mac.add(&phone).await;
    // Un téléphone connu se relie sans code ; un autre non, avec ou sans.
    let stranger = Phone::new().await;
    assert_eq!(stranger.refused(&mac, None).await, Refusal::Unknown);
    assert_eq!(stranger.refused(&mac, Some("deviné".into())).await, Refusal::Unknown);
    mac.invitation().await;
    assert_eq!(stranger.refused(&mac, None).await, Refusal::Unknown);
    assert_eq!(stranger.refused(&mac, Some("deviné".into())).await, Refusal::BadCode);
    assert!(mac.inner(|i| i.invited.is_some()), "un code faux ne consomme pas le vrai");
    assert!(phone.open(&mac, None).await.is_ok());
    assert_eq!(phones(&mac.state).unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_code_serves_once_and_not_for_long() {
    let mac = Mac::quiet().await;
    let phone = Phone::new().await;
    let code = mac.invitation().await.code;
    let (call, _) = tokio::join!(phone.open(&mac, Some(code.clone())), mac.say(true));
    let _call = call.unwrap();
    let other = Phone::new().await;
    assert_eq!(other.refused(&mac, Some(code.clone())).await, Refusal::Unknown, "déjà servi");
    // Remplacé par un autre, puis périmé.
    let replaced = mac.invitation().await.code;
    let last = mac.invitation().await.code;
    assert_eq!(other.refused(&mac, Some(replaced)).await, Refusal::BadCode);
    expire(&mac.state, mac.inner(|i| i.invited.as_ref().unwrap().id)).await;
    assert_eq!(other.refused(&mac, Some(last)).await, Refusal::Unknown);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_user_has_the_last_word() {
    let mac = Mac::quiet().await;
    let phone = Phone::new().await;
    let code = mac.invitation().await.code;
    let (refused, _) = tokio::join!(phone.refused(&mac, Some(code)), mac.say(false));
    assert_eq!(refused, Refusal::Declined);
    assert!(phones(&mac.state).unwrap().is_empty());
    until("l'extinction", || !mac.listening()).await;

    // Fermer la fenêtre du QR code pendant la question vaut refus.
    let code = mac.invitation().await.code;
    let closing = async {
        until("la question", || mac.inner(|i| i.asking.is_some())).await;
        cancel_invite(&mac.state).await;
    };
    let (refused, _) = tokio::join!(phone.open(&mac, Some(code)), closing);
    assert!(refused.is_err());
    assert!(phones(&mac.state).unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_removed_while_linked_is_cut_at_once() {
    let mac = Mac::quiet().await;
    let (phone, other) = (Phone::new().await, Phone::new().await);
    let call = mac.add(&phone).await;
    let kept = mac.add(&other).await;
    let (mut watch, _shown) = call.watch(None, Some(mac.session.clone())).await.unwrap();
    read_until(&mut watch, |u| matches!(u, Update::Session { .. })).await;
    remove(&mac.state, &phone.key()).await.unwrap();
    assert_eq!(refusal(call.closed().await), Refusal::Removed);
    assert!(watch.next().await.is_err());
    assert_eq!(refusal(call.run(Command::ListProjects).await.unwrap_err()), Refusal::Removed);
    assert_eq!(phone.refused(&mac, None).await, Refusal::Unknown);
    assert!(kept.run(Command::ListProjects).await.is_ok(), "l'autre téléphone reste relié");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_link_replaces_the_dead_one() {
    let mac = Mac::quiet().await;
    let phone = Phone::new().await;
    let old = mac.add(&phone).await;
    let new = phone.open(&mac, None).await.unwrap();
    assert_eq!(refusal(old.closed().await), Refusal::Replaced);
    assert!(new.run(Command::ListProjects).await.is_ok());
    assert_eq!(mac.inner(|i| i.links.len()), 1);
    assert!(info(&mac.state).unwrap().phones[0].linked);
    new.close();
    until("la fin de la liaison", || mac.inner(|i| i.links.is_empty())).await;
}

/// Ce qu'un téléphone modifié pourrait écrire à la place des messages prévus.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_off_the_list_does_nothing() {
    let mac = Mac::quiet().await;
    let phone = Phone::new().await;
    mac.add(&phone).await.close();
    let conn = phone.0.connect(mac.addr(), willy_remote::ALPN).await.unwrap();
    let ask = async |message: Value| -> Value {
        let (mut send, mut recv) = conn.open_bi().await.unwrap();
        willy_remote::wire::send(&mut send, &message).await.unwrap();
        willy_remote::wire::receive(&mut recv, willy_remote::wire::Limit::MAC).await.unwrap().unwrap()
    };
    ask(json!({"protocol": 1, "name": "iPhone de test"})).await;
    for command in [
        json!({"name": "delete_session", "id": mac.session}),
        json!({"name": "set_session_mode", "id": mac.session, "mode": "yolo"}),
        json!({"name": "respond_permission", "request_id": "r", "decision": "always"}),
        json!({"name": "save_settings", "settings": {}}),
    ] {
        let answer = ask(json!({"ask": "run", "command": command})).await;
        assert_eq!(answer, json!({"error": "Cette demande n'existe pas à distance."}));
    }
    let session = mac.state.store.session(&mac.session).unwrap();
    assert_ne!(session.permission_mode.as_deref(), Some("yolo"));
    let answer = ask(json!({"ask": "image", "session_id": "..", "name": "../t.db"})).await;
    assert!(answer["error"].is_string(), "{answer}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_older_phone_is_told_to_update() {
    let mac = Mac::quiet().await;
    let phone = Phone::new().await;
    mac.add(&phone).await.close();
    let conn = phone.0.connect(mac.addr(), willy_remote::ALPN).await.unwrap();
    let (mut send, _recv) = conn.open_bi().await.unwrap();
    willy_remote::wire::send(&mut send, &json!({"protocol": 0, "name": "vieux"})).await.unwrap();
    let willy_remote::iroh::endpoint::ConnectionError::ApplicationClosed(close) = conn.closed().await else { panic!() };
    assert_eq!(Refusal::from_code(close.error_code.into_inner()), Some(Refusal::PhoneTooOld));
}

/// Une demande suivie de bout en bout : message, accord, réponse, comme depuis la fenêtre.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_leads_a_whole_turn() {
    let mock = MockLlm::start(|_, n| {
        if n == 0 { Reply::call("bash", json!({"command": "echo bonjour"})) } else { Reply::text("C'est fait.") }
    })
    .await;
    let mac = Mac::new(&mock).await;
    let phone = Phone::new().await;
    let call = mac.add(&phone).await;
    let (mut watch, mut shown): (Watch, Shown) = call.watch(None, None).await.unwrap();
    let first = read_until(&mut watch, |_| true).await;
    assert!(matches!(&first[0], Update::Here { continued: false, running, asks, .. } if running.is_empty() && asks.is_empty()));

    let listed = call.run(Command::ListSessions { project_id: mac.project.clone() }).await.unwrap();
    assert_eq!(listed[0]["id"], mac.session.as_str());
    let message = Command::SendMessage { session_id: mac.session.clone(), text: "Dis bonjour.".into(), sent_id: "m1".into() };
    assert_eq!(call.run(message.clone()).await.unwrap(), true);

    // Pas encore à l'écran : la demande d'accord arrive quand même, entière, mais pas le fil.
    let before = read_until(&mut watch, |u| has(u, "permission_request")).await;
    let asked = events(&before).into_iter().find(|e| e["event"]["type"] == "permission_request").unwrap();
    assert_eq!(asked["event"]["detail"], "echo bonjour");
    assert!(events(&before).iter().all(|e| e["event"]["type"] != "user_message"));

    shown.show(Some(mac.session.clone())).await.unwrap();
    let opened = read_until(&mut watch, |u| matches!(u, Update::Session { .. })).await;
    let Some(Update::Session { data, .. }) = opened.last() else { unreachable!() };
    assert_eq!(data["messages"][0]["message"]["content"], "Dis bonjour.");
    // Le téléphone n'a pas eu la réponse et renvoie son message : il ne part pas deux fois.
    assert_eq!(call.run(message).await.unwrap(), true);
    assert_eq!(mac.state.store.all_messages(&mac.session).unwrap().iter().filter(|m| m.message.role == "user").count(), 1);
    assert!(mac.state.session(&mac.session, |s| s.queued.is_none()));
    assert_eq!(data["running"], true);

    let request_id = asked["event"]["request_id"].as_str().unwrap().to_string();
    let yes = Command::RespondPermission { request_id: request_id.clone(), allow: true };
    assert_eq!(call.run(yes.clone()).await.unwrap(), true);
    assert_eq!(call.run(yes).await.unwrap(), false, "seule la première réponse compte");
    let after = read_until(&mut watch, |u| has(u, "turn_end")).await;
    let said: String = events(&after).iter().filter(|e| e["event"]["type"] == "text_delta").map(|e| e["event"]["text"].as_str().unwrap().to_string()).collect();
    assert_eq!(said, "C'est fait.");
    assert!(events(&after).iter().all(|e| e["seq"].as_u64() > data["seq"].as_u64()), "rien n'est envoyé deux fois");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_back_from_sleep_gets_only_what_it_missed() {
    let mac = Mac::quiet().await;
    let phone = Phone::new().await;
    let call = mac.add(&phone).await;
    let (mut watch, _shown) = call.watch(None, Some(mac.session.clone())).await.unwrap();
    let start = read_until(&mut watch, |u| matches!(u, Update::Session { .. })).await;
    let Update::Here { at, .. } = &start[0] else { panic!("{start:?}") };
    call.close();

    let say = |text: &str| {
        let event = crate::types::AgentEvent::TextDelta { text: text.into() };
        mac.state.feed.agent(&crate::types::EventEnvelope { session_id: mac.session.clone(), parent: None, bot: None, event });
    };
    say("pendant ");
    say("la veille");
    let call = phone.open(&mac, None).await.unwrap();
    let (mut watch, _shown) = call.watch(Some(at.clone()), Some(mac.session.clone())).await.unwrap();
    let back = read_until(&mut watch, |u| has(u, "text_delta")).await;
    assert!(matches!(&back[0], Update::Here { continued: true, .. }));
    assert!(!back.iter().any(|u| matches!(u, Update::Session { .. })), "rien à relire");
    let missed: Vec<Value> = events(&back).into_iter().filter(|e| e["event"]["type"] == "text_delta").collect();
    assert_eq!(missed[0]["event"]["text"], "pendant la veille");

    // Willy relancé entre-temps : il relit.
    let elsewhere = Position { launch: "avant".into(), seq: 3 };
    let (mut watch, _shown) = call.watch(Some(elsewhere), Some(mac.session.clone())).await.unwrap();
    let again = read_until(&mut watch, |u| matches!(u, Update::Session { .. })).await;
    assert!(matches!(&again[0], Update::Here { continued: false, .. }));
    // Une session qui n'existe plus ne coupe pas le suivi.
    let (mut watch, _shown) = call.watch(None, Some("supprimée".into())).await.unwrap();
    read_until(&mut watch, |u| matches!(u, Update::Unreadable { .. })).await;
}

/// Ce que montre l'accueil : le Mac, ce qui tourne, ce qui est fini. Puis « Tout arrêter ».
#[tokio::test(flavor = "multi_thread")]
async fn home_tells_what_runs_and_stops_it_all() {
    let mock = MockLlm::start(|_, n| {
        if n == 0 { Reply::text("**En bref** : c'est fait.") } else { Reply::call("bash", json!({"command": "sleep 60", "timeout": 60})) }
    })
    .await;
    let mac = Mac::new(&mock).await;
    let phone = Phone::new().await;
    let call = mac.add(&phone).await;
    let mut status = call.run(Command::MacStatus).await.unwrap();
    let bots = status.as_object_mut().unwrap().remove("bots").unwrap();
    assert_eq!(bots[0], json!({"id": "zabrico", "name": "Zabrico", "color": "yellow", "icon": "apricot"}));
    // Le faux serveur de modèles n'en annonce aucun.
    assert_eq!(status, json!({"model": "mock", "ready": false, "permission_mode": "manual"}));
    assert_eq!(call.run(Command::Recent { since: i64::MAX }).await.unwrap(), json!([]));

    let say = |text: &str| Command::SendMessage { session_id: mac.session.clone(), text: text.into(), sent_id: text.into() };
    let recent = async || call.run(Command::Recent { since: 0 }).await.unwrap()[0].clone();
    call.run(say("Vas-y.")).await.unwrap();
    until("la fin du tour", || !mac.state.is_running(&mac.session)).await;
    let done = recent().await;
    assert_eq!((&done["running"], &done["outcome"], &done["said"]), (&json!(false), &json!("done"), &json!("**En bref** : c'est fait.")));
    assert!(mac.dir.ends_with(done["project"].as_str().unwrap()));

    let (mut watch, _shown) = call.watch(None, None).await.unwrap();
    call.run(say("Et maintenant ?")).await.unwrap();
    let started = read_until(&mut watch, |u| has(u, "permission_request")).await;
    assert!(events(&started).iter().any(|e| e["event"]["type"] == "tool_call"), "ce qu'elle fait se voit sans l'ouvrir");
    assert_eq!(call.run(say("Puis ceci.")).await.unwrap(), false, "attend la fin du tour");
    let busy = recent().await;
    assert_eq!((&busy["running"], &busy["doing"]["tool"], &busy["said"]), (&json!(true), &json!("bash"), &Value::Null));

    call.run(Command::StopAll).await.unwrap();
    until("l'arrêt", || !mac.state.is_running(&mac.session)).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!mac.state.is_running(&mac.session), "le message en attente ne relance rien");
    assert_eq!(recent().await["outcome"], "stopped");

    // Willy fermé en plein tour : une question sans réponse, et personne pour dire comment ça a fini.
    let store = &mac.state.store;
    let project = store.projects().unwrap().remove(0);
    let [cut, empty] = [(), ()].map(|()| store.create_session(&project.id).unwrap().id);
    store.add_message(&cut, None, &crate::types::Message::user("Vas-y.".into())).unwrap();
    let all = call.run(Command::Recent { since: 0 }).await.unwrap();
    let outcome = |id: &str| all.as_array().unwrap().iter().find(|r| r["session"]["id"] == *id).unwrap()["outcome"].clone();
    assert_eq!((outcome(&cut), outcome(&empty)), (json!("stopped"), Value::Null));
}

/// Beaucoup de texte d'un coup : il arrive entier, en un envoi par `PACE` au plus. Pas un nombre fixe : sous
/// Windows, une pause de 2 ms en dure 16.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_answer_takes_few_sends() {
    let mac = Mac::quiet().await;
    let phone = Phone::new().await;
    let call = mac.add(&phone).await;
    let (mut watch, _shown) = call.watch(None, Some(mac.session.clone())).await.unwrap();
    read_until(&mut watch, |u| matches!(u, Update::Session { .. })).await;
    let state = mac.state.clone();
    let session = mac.session.clone();
    let started = std::time::Instant::now();
    tokio::spawn(async move {
        for n in 0..300 {
            let event = crate::types::AgentEvent::TextDelta { text: format!("{n} ") };
            state.feed.agent(&crate::types::EventEnvelope { session_id: session.clone(), parent: None, bot: None, event });
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        state.feed.agent(&crate::types::EventEnvelope { session_id: session, parent: None, bot: None, event: crate::types::AgentEvent::AssistantEnd });
    });
    let sends = read_until(&mut watch, |u| has(u, "assistant_end")).await;
    let text: String = events(&sends).iter().filter_map(|e| e["event"]["text"].as_str().map(str::to_string)).collect();
    assert_eq!(text, (0..300).map(|n| format!("{n} ")).collect::<String>());
    let most = started.elapsed().as_millis() / super::watch::PACE.as_millis() + 2;
    assert!(sends.len() as u128 <= most, "{} envois, {most} au plus", sends.len());
}

#[test]
fn a_locked_keychain_does_not_silently_change_the_key_of_this_mac() {
    let path = std::env::temp_dir().join(format!("willy-key-{}.json", uuid::Uuid::new_v4()));
    let store = crate::secrets::SecretStore::file(path.clone());
    assert!(own_key(&store, true).is_err());
    let key = own_key(&store, false).unwrap();
    assert_eq!(own_key(&store, true).unwrap().public(), key.public());
    std::fs::remove_file(path).ok();
}

#[test]
fn the_qr_code_draws_the_whole_link() {
    let mac: EndpointId = SecretKey::generate().public();
    let link = Invitation { mac, code: uuid::Uuid::new_v4().simple().to_string() }.to_string();
    let (size, path) = qr(&link).unwrap();
    assert!((21..=57).contains(&size), "{size}");
    // Les trois coins de repère commencent en haut à gauche.
    assert!(path.starts_with("M0 0h1v1h-1z"));
}
