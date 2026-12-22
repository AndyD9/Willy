//! La liaison tenue par l'app, face à un faux Mac sur cette machine, sans réseau.

use crate::line::{Line, State, Told};
use crate::shelf::Shelf;
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use willy_remote::iroh::endpoint::Connection;
use willy_remote::iroh::{Endpoint, SecretKey};
use willy_remote::pairing::{Invitation, check_number};
use willy_remote::protocol::*;
use willy_remote::wire::{self, Limit};
use willy_remote::{Reach, bind, local_addr};

/// Une demande d'accord, telle que le Mac la raconte.
fn asked(id: &str, ordinary: serde_json::Value) -> serde_json::Value {
    json!({"seq": 9, "session_id": "s", "event": {"type": "permission_request", "request_id": id, "ordinary": ordinary}})
}

type Seen<T> = Arc<Mutex<Vec<T>>>;

/// Répond comme le Mac, sans Willy derrière.
#[derive(Clone)]
struct FakeMac {
    endpoint: Endpoint,
    hellos: Seen<Hello>,
    watches: Seen<(Option<Position>, Option<String>)>,
    shows: Seen<Option<String>>,
    links: Seen<Connection>,
    refuses: Arc<Mutex<Option<Refusal>>>,
}

impl FakeMac {
    async fn new() -> FakeMac {
        let endpoint = bind(SecretKey::generate(), Reach::ThisMachine).await.unwrap();
        let mac = FakeMac {
            endpoint,
            hellos: Arc::default(),
            watches: Arc::default(),
            shows: Arc::default(),
            links: Arc::default(),
            refuses: Arc::default(),
        };
        let me = mac.clone();
        tokio::spawn(async move {
            while let Some(incoming) = me.endpoint.accept().await {
                let me = me.clone();
                tokio::spawn(async move { me.serve(incoming.await.unwrap()).await });
            }
        });
        mac
    }

    async fn serve(&self, conn: Connection) -> Option<()> {
        let (mut send, mut recv) = conn.accept_bi().await.ok()?;
        let hello = wire::receive(&mut recv, Limit::PHONE).await.ok()??;
        self.hellos.lock().unwrap().push(hello);
        let refused = *self.refuses.lock().unwrap();
        if let Some(why) = refused {
            conn.close(why.code().into(), b"");
            return None;
        }
        wire::send(&mut send, &Welcome { protocol: PROTOCOL, name: "Mac de test".into(), willy: "1.2.3".into() }).await.ok()?;
        let _ = send.finish();
        self.links.lock().unwrap().push(conn.clone());
        while let Ok((mut send, mut recv)) = conn.accept_bi().await {
            let me = self.clone();
            tokio::spawn(async move {
                match wire::receive::<Request>(&mut recv, Limit::PHONE).await.ok()?? {
                    Request::Run { command } => wire::send(&mut send, &Answer::Ok(serde_json::to_value(command).unwrap())).await.ok()?,
                    Request::Image { .. } => wire::send(&mut send, &Answer::Error("pas d'image".into())).await.ok()?,
                    Request::Watch { from, show } => {
                        me.watches.lock().unwrap().push((from, show));
                        let at = Position { launch: "l".into(), seq: 7 };
                        wire::send(
                            &mut send,
                            &Update::Here {
                                at,
                                continued: false,
                                running: vec![],
                                asks: vec![asked("a", json!(true)), asked("b", json!(false))],
                            },
                        )
                        .await
                        .ok()?;
                        wire::send(&mut send, &Update::Events { seq: 9, events: vec![asked("c", json!(true)), asked("d", json!("true"))] })
                            .await
                            .ok()?;
                        while let Ok(Some(Show { session })) = wire::receive(&mut recv, Limit::PHONE).await {
                            me.shows.lock().unwrap().push(session);
                        }
                        // Le suivi dure autant que la liaison.
                        std::future::pending::<()>().await;
                    }
                }
                Some(())
            });
        }
        Some(())
    }

    fn cut(&self, why: Option<Refusal>) {
        let code = why.map_or(0, Refusal::code);
        self.links.lock().unwrap().last().unwrap().close(code.into(), b"");
    }
}

struct Phone {
    line: Arc<Line>,
    told: Seen<Told>,
    dir: PathBuf,
}

impl Drop for Phone {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

impl Phone {
    fn new(mac: &FakeMac) -> Phone {
        let dir = std::env::temp_dir()
            .join(format!("willy-mobile-{:x}", u64::from_be_bytes(SecretKey::generate().to_bytes()[..8].try_into().unwrap())));
        let shelf = Arc::new(Shelf::new(dir.clone()).unwrap());
        let told: Seen<Told> = Arc::default();
        let heard = told.clone();
        let line = Line::new(shelf, Reach::ThisMachine, move |t| heard.lock().unwrap().push(t));
        *line.address.lock().unwrap() = Some(local_addr(&mac.endpoint));
        tokio::spawn(line.clone().hold());
        Phone { line, told, dir }
    }

    async fn linked(mac: &FakeMac) -> Phone {
        let phone = Phone::new(mac);
        let link = Invitation { mac: mac.endpoint.id(), code: "abc".into() }.to_string();
        phone.line.pair(&link).await.unwrap();
        phone.until(State::Linked).await;
        phone
    }

    async fn until(&self, state: State) {
        until(&format!("{state:?}"), || self.line.status().state == state).await;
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

#[tokio::test(flavor = "multi_thread")]
async fn a_scanned_code_adds_the_mac_once_and_for_all() {
    let mac = FakeMac::new().await;
    let phone = Phone::new(&mac);
    assert_eq!(phone.line.status().state, State::Alone);
    assert_eq!(phone.line.pair("https://exemple.fr").await.unwrap_err().message, "Ce n'est pas un code de Willy.");
    let link = Invitation { mac: mac.endpoint.id(), code: "abc".into() }.to_string();
    let number = phone.line.pair(&link).await.unwrap();
    phone.until(State::Linked).await;
    let links = mac.links.lock().unwrap().clone();
    assert_eq!(number, check_number(&mac.endpoint.id(), &links[0].remote_id()), "le nombre que montre aussi le Mac");
    let codes: Vec<_> = mac.hellos.lock().unwrap().iter().map(|h| h.code.clone()).collect();
    assert_eq!(codes, [Some("abc".into()), None], "le code ne sert qu'une fois");
    assert!(phone.told.lock().unwrap().iter().any(|t| matches!(t, Told::Paired { failed: None, .. })));

    // L'app relancée retrouve son Mac et sa clé.
    let shelf = Shelf::new(phone.dir.clone()).unwrap();
    assert_eq!(shelf.mac().unwrap().name, "Mac de test");
    assert_eq!(shelf.key().unwrap().public(), links[0].remote_id());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_link_comes_back_where_it_was() {
    let mac = FakeMac::new().await;
    let phone = Phone::linked(&mac).await;
    until("les événements", || phone.told.lock().unwrap().iter().any(|t| matches!(t, Told::Update { update: Update::Events { .. } })))
        .await;
    phone.line.show(Some("s".into()));
    until("la session demandée", || *mac.shows.lock().unwrap() == [Some("s".to_string())]).await;
    mac.cut(None);
    until("une nouvelle liaison", || mac.watches.lock().unwrap().len() == 2).await;
    let again = mac.watches.lock().unwrap()[1].clone();
    assert_eq!(again, (Some(Position { launch: "l".into(), seq: 9 }), Some("s".into())), "il ne redemande que la suite");

    // Retour à l'écran : une liaison neuve sans attendre de voir que l'ancienne est morte.
    // Le nombre de liaisons n'est pas compté au plus juste : sur une machine chargée, une de plus
    // peut arriver, sans dommage puisqu'elle reprend où elle en était.
    phone.until(State::Linked).await;
    let before = mac.watches.lock().unwrap().len();
    phone.line.wake();
    until("la liaison du réveil", || mac.watches.lock().unwrap().len() > before).await;
    // L'écran rechargé ne sait plus rien : tout lui est raconté.
    phone.line.begin();
    until("le récit entier", || mac.watches.lock().unwrap().last() == Some(&(None, None))).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_phone_stops_calling_and_says_why() {
    let mac = FakeMac::new().await;
    let phone = Phone::linked(&mac).await;
    *mac.refuses.lock().unwrap() = Some(Refusal::Unknown);
    mac.cut(Some(Refusal::Removed));
    phone.until(State::Refused).await;
    assert_eq!(phone.line.status().refusal, Some(Refusal::Removed));
    let calls = mac.hellos.lock().unwrap().len();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(mac.hellos.lock().unwrap().len(), calls, "il n'insiste pas");
    let asked = phone.line.run(Command::ListProjects).await.unwrap_err();
    assert!(asked.lost);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forgotten_mac_leaves_nothing_behind() {
    let mac = FakeMac::new().await;
    let phone = Phone::linked(&mac).await;
    let shelf = Shelf::new(phone.dir.clone()).unwrap();
    let key = shelf.key().unwrap().public();
    shelf.keep("home", "{}").unwrap();
    assert!(shelf.keep("../mac", "x").is_err());
    for n in 0..12 {
        shelf.keep(&format!("session-{n}"), "{}").unwrap();
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!((shelf.kept("session-1").unwrap(), shelf.kept("session-2").unwrap()), (None, Some("{}".into())), "les dix dernières");
    phone.line.forget().await.unwrap();
    assert_eq!(phone.line.status().state, State::Alone);
    assert!(shelf.mac().is_none());
    assert_eq!(shelf.kept("home").unwrap(), None);
    assert_ne!(shelf.key().unwrap().public(), key, "la clé que le Mac connaît ne sert plus");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agreement_only_goes_through_approve() {
    let yes = |allow| Command::RespondPermission { request_id: "r".into(), allow };
    assert!(crate::gives(&yes(true)));
    assert!(!crate::gives(&yes(false)), "refuser ne demande jamais rien");
    assert!(!crate::gives(&Command::StopAll));
}

#[tokio::test(flavor = "multi_thread")]
async fn only_what_the_mac_calls_ordinary_skips_face_id() {
    let mac = FakeMac::new().await;
    let phone = Phone::linked(&mac).await;
    for _ in 0..100 {
        if phone.line.is_ordinary("c") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let skips: Vec<&str> = ["a", "b", "c", "d", "inconnue"].into_iter().filter(|id| phone.line.is_ordinary(id)).collect();
    assert_eq!(skips, ["a", "c"]);
}
