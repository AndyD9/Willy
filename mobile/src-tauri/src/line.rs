//! La liaison avec le Mac, tenue ouverte tant que l'app l'est : se relier, suivre ce qui se passe, et
//! recommencer quand elle tombe. L'écran n'a qu'à écouter (`Told`) et demander (`run`).

use crate::shelf::{Mac, Shelf};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};
use willy_remote::iroh::{Endpoint, EndpointAddr, EndpointId};
use willy_remote::pairing::{Invitation, check_number};
use willy_remote::phone::{Link, LinkError};
use willy_remote::protocol::{Command, Position, Refusal, Update};
use willy_remote::{Reach, bind};

/// Nom montré sur le Mac. iOS ne donne plus celui que l'utilisateur a choisi.
const NAME: &str = if cfg!(target_os = "ios") { "iPhone" } else { "Essai sur ce Mac" };
/// Temps laissé au Mac pour répondre.
const PATIENCE: Duration = Duration::from_secs(15);
/// Temps laissé à une demande : un diff peut être long à calculer, puis à transporter.
const ANSWER: Duration = Duration::from_secs(60);
/// Attente au plus entre deux essais.
const LONGEST_WAIT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Aucun Mac : il reste à en relier un.
    Alone,
    Connecting,
    Linked,
    /// Le Mac ne répond pas. De nouveaux essais suivent.
    Away,
    /// Le Mac ne veut plus de ce téléphone, ou l'un des deux est trop vieux. Rien ne suit.
    Refused,
}

#[derive(Clone, Debug, Serialize)]
pub struct Status {
    pub state: State,
    pub mac: Option<Mac>,
    /// Absent : la raison du refus.
    pub refusal: Option<Refusal>,
}

/// Ce que l'écran apprend.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "told", rename_all = "snake_case")]
pub enum Told {
    Link(Status),
    /// `failed` : pourquoi le Mac n'a pas été ajouté ; rien s'il l'est.
    Paired {
        failed: Option<String>,
        refusal: Option<Refusal>,
    },
    Update {
        update: Update,
    },
}

/// Pourquoi une demande n'a pas abouti.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Failure {
    /// Le Mac ne l'a peut-être pas reçue ; sinon, c'est lui qui a dit non.
    pub lost: bool,
    pub message: String,
}

impl From<LinkError> for Failure {
    fn from(e: LinkError) -> Self {
        Failure { lost: !matches!(e, LinkError::Failed(_)), message: e.to_string() }
    }
}

fn lost(message: impl ToString) -> LinkError {
    LinkError::Lost(message.to_string())
}

/// L'identifiant d'une demande d'accord que le Mac dit ordinaire.
fn ordinary(event: &Value) -> Option<String> {
    let e = &event["event"];
    let yes = e["type"] == "permission_request" && e["ordinary"] == true;
    yes.then(|| e["request_id"].as_str().map(String::from))?
}

struct Inner {
    status: Status,
    link: Option<Arc<Link>>,
    endpoint: Option<Endpoint>,
    /// Dernier événement reçu : au retour, le Mac n'envoie que la suite.
    at: Option<Position>,
    /// Session à l'écran.
    show: Option<String>,
    /// Pour le dire à la liaison ouverte.
    shows: Option<mpsc::UnboundedSender<Option<String>>>,
    pairing: Option<JoinHandle<()>>,
    /// Demandes d'accord que le Mac dit ordinaires : elles seules se passent de Face ID.
    ordinary: HashSet<String>,
    /// Récit en cours, compté à chaque écran rechargé (`begin`) : une liaison ouverte pour un récit
    /// d'avant ne remet plus de position et ne raconte plus rien, sans quoi l'écran neuf n'aurait que la suite.
    story: u64,
}

pub struct Line {
    shelf: Arc<Shelf>,
    reach: Reach,
    tell: Box<dyn Fn(Told) + Send + Sync>,
    inner: Mutex<Inner>,
    /// Recommencer tout de suite : retour à l'écran, Mac ajouté ou oublié.
    nudge: Notify,
    /// Adresse du Mac dans les tests, où rien n'est publié.
    #[cfg(test)]
    pub address: Mutex<Option<EndpointAddr>>,
}

impl Line {
    pub fn new(shelf: Arc<Shelf>, reach: Reach, tell: impl Fn(Told) + Send + Sync + 'static) -> Arc<Self> {
        let mac = shelf.mac();
        let state = if mac.is_some() { State::Connecting } else { State::Alone };
        let status = Status { state, mac, refusal: None };
        let inner = Inner {
            status,
            link: None,
            endpoint: None,
            at: None,
            show: None,
            shows: None,
            pairing: None,
            ordinary: HashSet::new(),
            story: 0,
        };
        Arc::new(Line {
            shelf,
            reach,
            tell: Box::new(tell),
            inner: Mutex::new(inner),
            nudge: Notify::new(),
            #[cfg(test)]
            address: Mutex::default(),
        })
    }

    pub fn status(&self) -> Status {
        self.inner.lock().unwrap().status.clone()
    }

    /// L'écran vient de s'ouvrir et ne sait rien : la prochaine liaison raconte tout.
    pub fn begin(&self) -> Status {
        let mut inner = self.inner.lock().unwrap();
        inner.at = None;
        inner.show = None;
        inner.story += 1;
        self.nudge.notify_one();
        inner.status.clone()
    }

    /// L'app revient à l'écran : l'ancienne liaison est morte, même si rien ne le dit encore.
    pub fn wake(&self) {
        self.nudge.notify_one();
    }

    /// Change la session à l'écran : le Mac l'envoie en entier, puis sa suite.
    pub fn show(&self, session: Option<String>) {
        let mut inner = self.inner.lock().unwrap();
        inner.show = session.clone();
        if let Some(shows) = &inner.shows {
            let _ = shows.send(session);
        }
    }

    fn link(&self) -> Result<Arc<Link>, LinkError> {
        self.inner.lock().unwrap().link.clone().ok_or_else(|| lost("Le Mac ne répond pas."))
    }

    pub async fn run(&self, command: Command) -> Result<Value, Failure> {
        let link = self.link()?;
        Ok(timeout(ANSWER, link.run(command)).await.map_err(|_| lost("Le Mac met trop de temps à répondre."))??)
    }

    pub async fn image(&self, session: &str, name: &str) -> Result<Vec<u8>, Failure> {
        let link = self.link()?;
        Ok(timeout(ANSWER, link.image(session, name)).await.map_err(|_| lost("L'image met trop de temps à venir."))??)
    }

    /// La liaison passe-t-elle tout droit, ou par un relais ? Rien tant qu'il n'y en a pas.
    pub fn direct(&self) -> Option<bool> {
        self.link().ok()?.direct()
    }

    /// Tient la liaison ouverte. À lancer une fois.
    pub async fn hold(self: Arc<Self>) {
        let mut failures = 0;
        loop {
            let Some(mac) = self.status().mac else {
                self.nudge.notified().await;
                continue;
            };
            let ended = tokio::select! {
                Err(e) = self.linked(&mac) => Some(e),
                _ = self.nudge.notified() => None,
            };
            let was_linked = self.status().state == State::Linked;
            self.unlink();
            if was_linked {
                failures = 0;
            }
            match ended {
                None => {
                    failures = 0;
                    let endpoint = self.inner.lock().unwrap().endpoint.clone();
                    if let Some(endpoint) = endpoint {
                        // Au réveil, le réseau n'est peut-être plus le même.
                        endpoint.network_change().await;
                    }
                }
                // Willy se ferme sur le Mac : il reviendra.
                Some(LinkError::Refused(why)) if why != Refusal::Closing => {
                    self.becomes(State::Refused, Some(why));
                    self.nudge.notified().await;
                }
                Some(_) => {
                    self.becomes(State::Away, None);
                    // iOS peut avoir fermé les prises réseau de l'app pendant sa mise en veille.
                    if failures > 0 {
                        self.close_endpoint().await;
                    }
                    let wait = Duration::from_secs(1 << failures.min(5)).min(LONGEST_WAIT);
                    failures += 1;
                    tokio::select! {
                        _ = sleep(wait) => {}
                        _ = self.nudge.notified() => {}
                    }
                }
            }
        }
    }

    /// Une liaison, jusqu'à ce qu'elle tombe.
    async fn linked(&self, mac: &Mac) -> Result<Infallible, LinkError> {
        // Pendant les nouveaux essais, le Mac reste dit absent.
        if self.status().state != State::Away {
            self.becomes(State::Connecting, None);
        }
        let endpoint = self.endpoint().await?;
        let open = Link::open(&endpoint, self.address_of(mac.key), NAME, None);
        let link = Arc::new(timeout(PATIENCE, open).await.map_err(|_| lost("Le Mac ne répond pas."))??);
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (from, show, story) = {
            let mut inner = self.inner.lock().unwrap();
            inner.shows = Some(tx);
            (inner.at.clone(), inner.show.clone(), inner.story)
        };
        let (mut watch, mut shown) = link.watch(from, show).await?;
        self.inner.lock().unwrap().link = Some(link.clone());
        self.know(&Mac { key: mac.key, name: link.mac.name.clone(), willy: link.mac.willy.clone() });
        self.becomes(State::Linked, None);
        let telling = async {
            loop {
                let update = watch.next().await?;
                if self.follow(&update, story) {
                    (self.tell)(Told::Update { update });
                }
            }
        };
        let showing = async {
            while let Some(session) = rx.recv().await {
                shown.show(session).await?;
            }
            std::future::pending().await
        };
        tokio::select! {
            ended = telling => ended,
            ended = showing => ended,
        }
    }

    /// Retient où en est le récit ; faux si la liaison sert un récit d'avant : l'écran ne l'attend plus.
    fn follow(&self, update: &Update, story: u64) -> bool {
        let mut inner = self.inner.lock().unwrap();
        if inner.story != story {
            return false;
        }
        match update {
            Update::Here { at, asks, .. } => {
                inner.at = Some(at.clone());
                inner.ordinary = asks.iter().filter_map(ordinary).collect();
            }
            Update::Events { seq, events } => {
                inner.ordinary.extend(events.iter().filter_map(ordinary));
                if let Some(at) = &mut inner.at {
                    at.seq = *seq;
                }
            }
            Update::Session { .. } | Update::Unreadable { .. } => {}
        }
        true
    }

    /// Cette demande est-elle une modification ordinaire ? Non si le Mac ne l'a pas dit.
    pub fn is_ordinary(&self, request_id: &str) -> bool {
        self.inner.lock().unwrap().ordinary.contains(request_id)
    }

    fn unlink(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.shows = None;
        if let Some(link) = inner.link.take() {
            link.close();
        }
    }

    fn becomes(&self, state: State, refusal: Option<Refusal>) {
        let status = {
            let mut inner = self.inner.lock().unwrap();
            // Mac oublié pendant l'essai : il n'y a plus rien à en dire.
            if inner.status.mac.is_none() {
                return;
            }
            inner.status.state = state;
            inner.status.refusal = refusal;
            inner.status.clone()
        };
        (self.tell)(Told::Link(status));
    }

    /// Retient le nom et la version du Mac, qui changent avec le temps.
    fn know(&self, mac: &Mac) {
        let mut inner = self.inner.lock().unwrap();
        if inner.status.mac.as_ref().is_some_and(|m| m != mac) {
            let _ = self.shelf.set_mac(mac);
            inner.status.mac = Some(mac.clone());
        }
    }

    async fn endpoint(&self) -> Result<Endpoint, LinkError> {
        let key = self.shelf.key().map_err(|e| lost(format!("{e:#}")))?;
        // Un Mac oublié emporte la clé : le point de liaison qui la portait ne sert plus.
        if let Some(endpoint) = self.inner.lock().unwrap().endpoint.clone().filter(|e| e.id() == key.public()) {
            return Ok(endpoint);
        }
        let endpoint = bind(key, self.reach).await.map_err(lost)?;
        self.inner.lock().unwrap().endpoint = Some(endpoint.clone());
        Ok(endpoint)
    }

    async fn close_endpoint(&self) {
        let endpoint = self.inner.lock().unwrap().endpoint.take();
        if let Some(endpoint) = endpoint {
            endpoint.close().await;
        }
    }

    #[cfg(not(test))]
    fn address_of(&self, mac: EndpointId) -> EndpointAddr {
        mac.into()
    }

    #[cfg(test)]
    fn address_of(&self, mac: EndpointId) -> EndpointAddr {
        self.address.lock().unwrap().clone().unwrap_or_else(|| mac.into())
    }

    /// Demande à rejoindre le Mac dont on a lu le QR code. Rend le nombre à comparer ; la suite arrive
    /// par `Told::Paired`, quand l'utilisateur a répondu sur le Mac.
    pub async fn pair(self: &Arc<Self>, text: &str) -> Result<String, Failure> {
        let Invitation { mac, code } =
            text.parse().map_err(|_| Failure { lost: false, message: "Ce n'est pas un code de Willy.".into() })?;
        let endpoint = self.endpoint().await?;
        let number = check_number(&mac, &endpoint.id());
        let line = self.clone();
        let task = tokio::spawn(async move {
            let (failed, refusal) = match Link::open(&endpoint, line.address_of(mac), NAME, Some(code)).await {
                Ok(link) => {
                    let mac = Mac { key: mac, name: link.mac.name.clone(), willy: link.mac.willy.clone() };
                    link.close();
                    (line.adopt(mac).err().map(|e| format!("{e:#}")), None)
                }
                Err(LinkError::Refused(why)) => (Some(LinkError::Refused(why).to_string()), Some(why)),
                Err(e) => (Some(e.to_string()), None),
            };
            (line.tell)(Told::Paired { failed, refusal });
        });
        if let Some(before) = self.inner.lock().unwrap().pairing.replace(task) {
            before.abort();
        }
        Ok(number)
    }

    /// Abandonne l'ajout en cours : le Mac retire sa question.
    pub fn cancel_pair(&self) {
        if let Some(task) = self.inner.lock().unwrap().pairing.take() {
            task.abort();
        }
    }

    fn adopt(&self, mac: Mac) -> anyhow::Result<()> {
        self.shelf.set_mac(&mac)?;
        let mut inner = self.inner.lock().unwrap();
        inner.status = Status { state: State::Connecting, mac: Some(mac), refusal: None };
        inner.at = None;
        self.nudge.notify_one();
        Ok(())
    }

    pub async fn forget(&self) -> anyhow::Result<()> {
        let status = {
            let mut inner = self.inner.lock().unwrap();
            inner.status = Status { state: State::Alone, mac: None, refusal: None };
            inner.at = None;
            inner.show = None;
            inner.status.clone()
        };
        self.nudge.notify_one();
        self.unlink();
        self.close_endpoint().await;
        let forgotten = self.shelf.forget();
        (self.tell)(Told::Link(status));
        forgotten
    }
}
