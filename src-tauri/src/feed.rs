//! Ce qui se passe dans Willy, raconté à tous ceux qui regardent : la fenêtre, et les
//! téléphones reliés (`remote/`). Chaque événement reçoit un numéro, et les derniers sont
//! gardés : un client coupé un moment demande la suite au lieu de tout relire.
//!
//! - `Feed` : numérotation, abonnés, reprise ;
//! - `live.rs` : ce qu'un tour a de visible sans être encore en base (réponse en cours
//!   d'écriture, demandes d'accord), pour qui ouvre ou rouvre une session en plein tour.

mod live;
#[cfg(test)]
mod tests;

use crate::types::*;
use live::Live;
use serde::Serialize;
pub use willy_remote::protocol::Position;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

/// Événements gardés pour une reprise, en nombre et en octets (à peu près) : de quoi couvrir
/// plusieurs minutes d'écriture. Au-delà, le client relit la session.
const KEPT_EVENTS: usize = 20_000;
const KEPT_BYTES: usize = 8 * 1024 * 1024;
/// Place prise par un événement en plus de son texte.
const EVENT_BYTES: usize = 200;

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Happening {
    /// Un événement d'agent, dans une session.
    Agent(EventEnvelope),
    /// Quelque chose à relire (« settings », « sessions », « session-reload »…), avec un texte
    /// (l'id d'une session, d'un projet, ou rien).
    Signal { name: String, payload: String },
}

impl Happening {
    fn bytes(&self) -> usize {
        let text = match self {
            Happening::Signal { .. } => 0,
            Happening::Agent(env) => match &env.event {
                AgentEvent::TextDelta { text } | AgentEvent::ReasoningDelta { text } | AgentEvent::UserMessage { text, .. } => text.len(),
                AgentEvent::ToolCall { arguments, .. } => arguments.len(),
                AgentEvent::ToolResult { content, .. } => content.len(),
                AgentEvent::PermissionRequest { detail, .. } => detail.len(),
                AgentEvent::Compacted { summary, .. } => summary.len(),
                _ => 0,
            },
        };
        EVENT_BYTES + text
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Numbered {
    pub seq: u64,
    #[serde(flatten)]
    pub what: Happening,
}

/// Reçoit les événements, dans l'ordre. Appelé sous le verrou du fil : il doit rendre la main
/// aussitôt, sans rien publier ni s'abonner.
pub type Sink = Box<dyn Fn(&Numbered) + Send + Sync>;

#[derive(Default)]
struct Inner {
    /// Dernier numéro donné.
    seq: u64,
    recent: VecDeque<Numbered>,
    recent_bytes: usize,
    sinks: Vec<(u64, Sink)>,
    next_sink: u64,
    live: HashMap<String, Live>,
}

pub struct Feed {
    launch: String,
    inner: Arc<Mutex<Inner>>,
}

/// Un abonnement, retiré quand il est lâché.
#[must_use = "l'abonnement s'arrête dès qu'il est lâché"]
pub struct Subscription {
    id: u64,
    inner: Arc<Mutex<Inner>>,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.inner.lock().unwrap().sinks.retain(|(id, _)| *id != self.id);
    }
}

/// Ce qu'il faut ajouter aux messages enregistrés d'une session pour la voir telle qu'elle est.
pub struct Snapshot {
    /// Dernier événement compris dans cette image : les suivants s'y ajoutent.
    pub seq: u64,
    /// Événements à rejouer après les messages enregistrés.
    pub live: Vec<EventEnvelope>,
}

impl Default for Feed {
    fn default() -> Self {
        Feed { launch: uuid::Uuid::new_v4().simple().to_string(), inner: Arc::default() }
    }
}

impl Feed {
    pub fn agent(&self, env: &EventEnvelope) {
        self.publish(Happening::Agent(env.clone()));
    }

    pub fn signal(&self, name: &str, payload: &str) {
        self.publish(Happening::Signal { name: name.into(), payload: payload.into() });
    }

    /// Numérote, retient et envoie d'un seul geste : tous les abonnés ont la même suite.
    fn publish(&self, what: Happening) {
        let mut inner = self.inner.lock().unwrap();
        inner.seq += 1;
        let seq = inner.seq;
        if let Happening::Agent(env) = &what {
            inner.live.entry(env.session_id.clone()).or_default().record(env);
        }
        inner.recent_bytes += what.bytes();
        let event = Numbered { seq, what };
        for (_, sink) in &inner.sinks {
            sink(&event);
        }
        inner.recent.push_back(event);
        while inner.recent.len() > KEPT_EVENTS || inner.recent_bytes > KEPT_BYTES {
            let Some(old) = inner.recent.pop_front() else { break };
            inner.recent_bytes -= old.what.bytes();
        }
    }

    /// Ajoute un client : il reçoit ce qui suit.
    pub fn subscribe(&self, sink: Sink) -> Subscription {
        let mut inner = self.inner.lock().unwrap();
        let id = inner.next_sink;
        inner.next_sink += 1;
        inner.sinks.push((id, sink));
        Subscription { id, inner: self.inner.clone() }
    }

    pub fn position(&self) -> Position {
        Position { launch: self.launch.clone(), seq: self.inner.lock().unwrap().seq }
    }

    /// Ce qui s'est passé depuis `at`, sans trou. Rien de sûr à donner (trop ancien, ou Willy a été
    /// relancé) : `None`, et le client relit les sessions qu'il montre.
    pub fn since(&self, at: &Position) -> Option<Vec<Numbered>> {
        let inner = self.inner.lock().unwrap();
        // Le premier événement qu'il n'a pas est encore là (ou il les a tous).
        let kept = at.seq == inner.seq || inner.recent.front().is_some_and(|e| e.seq <= at.seq + 1);
        let known = at.launch == self.launch && at.seq <= inner.seq && kept;
        known.then(|| inner.recent.iter().skip_while(|e| e.seq <= at.seq).cloned().collect())
    }

    pub fn snapshot(&self, session: &str) -> Snapshot {
        let inner = self.inner.lock().unwrap();
        let live = inner.live.get(session);
        Snapshot { seq: inner.seq, live: live.map(|l| l.replay(session)).unwrap_or_default() }
    }

    /// Demandes d'accord encore sans réponse dans la session.
    pub fn asks(&self, session: &str) -> Vec<String> {
        self.inner.lock().unwrap().live.get(session).map(Live::asks).unwrap_or_default()
    }

    /// Demandes d'accord encore sans réponse, dans toutes les sessions.
    pub fn all_asks(&self) -> Vec<EventEnvelope> {
        self.inner.lock().unwrap().live.values().flat_map(Live::waiting).cloned().collect()
    }

    /// Dernier outil lancé et pas encore fini, dans ce fil de la session.
    pub fn open_call(&self, session: &str, parent: Option<&str>) -> Option<String> {
        self.inner.lock().unwrap().live.get(session)?.open_call(parent)
    }

    /// Dernier outil lancé par le fil principal : son nom et ses arguments.
    pub fn doing(&self, session: &str) -> Option<(String, String)> {
        self.inner.lock().unwrap().live.get(session)?.doing.clone()
    }

    /// Comment le dernier tour s'est fini, et l'erreur qui l'a arrêté.
    pub fn ending(&self, session: &str) -> (Option<Outcome>, Option<String>) {
        self.inner.lock().unwrap().live.get(session).map(Live::ending).unwrap_or_default()
    }

    /// L'erreur du dernier tour ne concerne plus le fil (message retiré).
    pub fn clear_error(&self, session: &str) {
        if let Some(live) = self.inner.lock().unwrap().live.get_mut(session) {
            live.clear_error();
        }
    }

    pub fn forget(&self, session: &str) {
        self.inner.lock().unwrap().live.remove(session);
    }
}
