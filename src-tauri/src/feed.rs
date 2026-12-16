//! Ce qui se passe dans Willy, raconté à tous ceux qui regardent : la fenêtre, et bientôt un
//! téléphone (docs/PLAN-mobile.md). Chaque événement reçoit un numéro, et les derniers sont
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

/// Où en est un client : le lancement de Willy qu'il suivait, et le dernier numéro reçu.
#[derive(Clone, Debug, PartialEq)]
pub struct Position {
    pub launch: String,
    pub seq: u64,
}

/// Ce qu'un abonné doit faire en arrivant.
#[derive(Debug, PartialEq)]
pub enum Resume {
    /// Il a reçu tout ce qu'il avait manqué.
    Continued,
    /// Trop ancien, ou Willy a été relancé : il doit relire les sessions qu'il montre.
    Reread,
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

    /// Ajoute un client. `from` : où il en était ; il reçoit d'abord ce qu'il a manqué, sans trou
    /// ni doublon avec la suite.
    pub fn subscribe(&self, from: Option<&Position>, sink: Sink) -> (Subscription, Resume) {
        let mut inner = self.inner.lock().unwrap();
        let known = from.filter(|p| p.launch == self.launch && p.seq <= inner.seq).filter(|p| {
            // Le premier événement qu'il n'a pas est encore là (ou il les a tous).
            p.seq == inner.seq || inner.recent.front().is_some_and(|e| e.seq <= p.seq + 1)
        });
        if let Some(p) = known {
            inner.recent.iter().filter(|e| e.seq > p.seq).for_each(&sink);
        }
        let resume = if known.is_some() { Resume::Continued } else { Resume::Reread };
        let id = inner.next_sink;
        inner.next_sink += 1;
        inner.sinks.push((id, sink));
        (Subscription { id, inner: self.inner.clone() }, resume)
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

    /// Dernier outil lancé et pas encore fini, dans ce fil de la session.
    pub fn open_call(&self, session: &str, parent: Option<&str>) -> Option<String> {
        self.inner.lock().unwrap().live.get(session)?.open_call(parent)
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

    #[cfg(test)]
    fn position(&self) -> Position {
        Position { launch: self.launch.clone(), seq: self.inner.lock().unwrap().seq }
    }
}
