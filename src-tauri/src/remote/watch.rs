//! Ce qu'un téléphone voit passer. Un relais porte environ 1 Mbit/s : la session à l'écran est
//! envoyée en entier, son texte par morceaux regroupés ; des autres, seulement leur état.

use crate::feed::{Happening, Numbered, Position};
use crate::state::AppState;
use crate::types::{AgentEvent, EventEnvelope};
use anyhow::Result;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Notify, mpsc};
use willy_remote::iroh::endpoint::{RecvStream, SendStream};
use willy_remote::protocol::{Show, Update};
use willy_remote::wire::{self, Limit};

/// Temps laissé aux événements pour s'accumuler : dix envois par seconde au plus.
pub(super) const PACE: Duration = Duration::from_millis(100);
/// Événements passés sous silence avant de dire au téléphone où il en est : sans ça, une autre
/// session qui écrit longtemps le ferait tout relire à sa prochaine liaison.
const QUIET: u64 = 1000;
/// Ce qu'un téléphone peut avoir à relire. Le reste (réglages, canevas, serveurs) ne s'y voit pas.
const SIGNALS: [&str; 4] = ["sessions", "session-reload", "objectives", "machine"];

/// Raconte au téléphone ce qui se passe, jusqu'à ce qu'il arrête d'écouter.
pub(super) async fn run(
    state: &Arc<AppState>,
    from: Option<Position>,
    show: Option<String>,
    send: &mut SendStream,
    mut recv: RecvStream,
) -> Result<()> {
    let (tx, shows) = mpsc::channel(4);
    // Lu à part : une lecture interrompue perdrait le début du message.
    let reading = async move {
        while let Some(show) = wire::receive::<Show>(&mut recv, Limit::PHONE).await? {
            if tx.send(show.session).await.is_err() {
                break;
            }
        }
        anyhow::Ok(())
    };
    let news = Arc::new(Notify::new());
    let bell = news.clone();
    let _link = state.feed.subscribe(Box::new(move |_| bell.notify_one()));
    let telling = async {
        let mut teller = Teller { state, send, at: state.feed.position(), told: 0, shown: show, floor: 0 };
        teller.begin(from).await?;
        teller.follow(shows, &news).await
    };
    tokio::select! {
        r = reading => r,
        r = telling => r,
    }
}

struct Teller<'a> {
    state: &'a Arc<AppState>,
    send: &'a mut SendStream,
    /// Dernier événement traité, et dernier numéro annoncé au téléphone.
    at: Position,
    told: u64,
    shown: Option<String>,
    /// La session à l'écran a été envoyée avec ce qui s'est passé jusqu'à ce numéro.
    floor: u64,
}

impl Teller<'_> {
    async fn begin(&mut self, from: Option<Position>) -> Result<()> {
        match from.filter(|p| self.state.feed.since(p).is_some()) {
            Some(at) => {
                self.floor = at.seq;
                self.at = at;
                self.here(true).await?;
                self.news().await
            }
            None => self.restart().await,
        }
    }

    async fn follow(&mut self, mut shows: mpsc::Receiver<Option<String>>, news: &Notify) -> Result<()> {
        loop {
            tokio::select! {
                show = shows.recv() => {
                    let Some(shown) = show else { return Ok(()) };
                    self.shown = shown;
                    self.session().await?;
                }
                _ = news.notified() => {
                    self.news().await?;
                    tokio::time::sleep(PACE).await;
                }
            }
        }
    }

    /// Le téléphone repart de l'état présent.
    async fn restart(&mut self) -> Result<()> {
        self.at = self.state.feed.position();
        self.here(false).await?;
        self.session().await
    }

    async fn here(&mut self, continued: bool) -> Result<()> {
        self.told = self.at.seq;
        let asks = self.state.feed.all_asks().iter().map(serde_json::to_value).collect::<Result<_, _>>()?;
        let here = Update::Here { at: self.at.clone(), continued, running: self.state.running(), asks };
        Ok(wire::send_packed(self.send, &here).await?)
    }

    /// Envoie la session à l'écran, en entier.
    async fn session(&mut self) -> Result<()> {
        let Some(id) = self.shown.clone() else { return Ok(()) };
        let (state, wanted) = (self.state.clone(), id.clone());
        let read = tokio::task::spawn_blocking(move || {
            let data = crate::commands::sessions::session_data(&state, &wanted)?;
            anyhow::Ok((data.seq, serde_json::to_value(data)?))
        });
        let update = match read.await? {
            Ok((seq, data)) => {
                self.floor = seq;
                Update::Session { id, data }
            }
            Err(e) => Update::Unreadable { id, message: format!("{e:#}") },
        };
        Ok(wire::send_packed(self.send, &update).await?)
    }

    /// Envoie ce qui s'est passé depuis la dernière fois.
    async fn news(&mut self) -> Result<()> {
        // Un téléphone trop lent ne retient rien en mémoire : il repart de l'état présent.
        let Some(events) = self.state.feed.since(&self.at) else { return self.restart().await };
        let Some(last) = events.last() else { return Ok(()) };
        self.at.seq = last.seq;
        let events = gathered(events, self.shown.as_deref(), self.floor);
        if events.is_empty() && self.at.seq - self.told < QUIET {
            return Ok(());
        }
        self.told = self.at.seq;
        let events = events.iter().map(serde_json::to_value).collect::<Result<_, _>>()?;
        Ok(wire::send_packed(self.send, &Update::Events { seq: self.at.seq, events }).await?)
    }
}

/// Ce que le téléphone a besoin de savoir, les morceaux d'un même texte réunis.
fn gathered(events: Vec<Numbered>, shown: Option<&str>, floor: u64) -> Vec<Numbered> {
    let mut out: Vec<Numbered> = Vec::new();
    for mut event in events.into_iter().filter(|e| concerns(e, shown, floor)) {
        lighten(&mut event, shown);
        if !joined(&mut out, &event) {
            out.push(event);
        }
    }
    out
}

fn concerns(event: &Numbered, shown: Option<&str>, floor: u64) -> bool {
    match &event.what {
        Happening::Signal { name, .. } => SIGNALS.contains(&name.as_str()),
        Happening::Agent(env) if shown == Some(env.session_id.as_str()) => event.seq > floor,
        // L'état d'une session : ce qu'elle fait, en attente d'un accord, finie ; et son titre.
        Happening::Agent(env) if env.parent.is_none() && matches!(env.event, AgentEvent::ToolCall { .. }) => true,
        Happening::Agent(env) => matches!(
            env.event,
            AgentEvent::TurnStart
                | AgentEvent::TurnEnd { .. }
                | AgentEvent::PermissionRequest { .. }
                | AgentEvent::PermissionResolved { .. }
                | AgentEvent::Title { .. }
        ),
    }
}

/// D'une session qui n'est pas à l'écran, un outil ne dit que ce qu'il fait.
fn lighten(event: &mut Numbered, shown: Option<&str>) {
    if let Happening::Agent(env) = &mut event.what
        && shown != Some(env.session_id.as_str())
        && let AgentEvent::ToolCall { arguments, .. } = &mut env.event
    {
        *arguments = super::recent::brief(arguments);
    }
}

/// Ajoute un morceau de texte au précédent du même fil, si rien d'autre n'est arrivé entre les deux
/// dans ce fil. Plusieurs sous-agents écrivent en même temps : leurs morceaux se croisent.
fn joined(out: &mut [Numbered], event: &Numbered) -> bool {
    let Happening::Agent(EventEnvelope { session_id, parent, event, .. }) = &event.what else { return false };
    let before = out.iter_mut().rev().find_map(|e| match &mut e.what {
        Happening::Agent(env) if env.session_id == *session_id && env.parent == *parent => Some(&mut env.event),
        _ => None,
    });
    match (before, event) {
        (Some(AgentEvent::TextDelta { text }), AgentEvent::TextDelta { text: more })
        | (Some(AgentEvent::ReasoningDelta { text }), AgentEvent::ReasoningDelta { text: more }) => {
            text.push_str(more);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(seq: u64, session: &str, parent: Option<&str>, event: AgentEvent) -> Numbered {
        let env = EventEnvelope { session_id: session.into(), parent: parent.map(Into::into), bot: None, event };
        Numbered { seq, what: Happening::Agent(env) }
    }

    fn text(seq: u64, session: &str, parent: Option<&str>, t: &str) -> Numbered {
        event(seq, session, parent, AgentEvent::TextDelta { text: t.into() })
    }

    fn texts(out: &[Numbered]) -> Vec<(u64, String)> {
        let read = |e: &Numbered| match &e.what {
            Happening::Agent(EventEnvelope { event: AgentEvent::TextDelta { text }, .. }) => (e.seq, text.clone()),
            other => (e.seq, format!("{:?}", serde_json::to_value(other).unwrap()["event"]["type"])),
        };
        out.iter().map(read).collect()
    }

    #[test]
    fn pieces_of_one_text_are_sent_together_and_never_across_something_else() {
        let events = vec![
            text(1, "s", None, "Je "),
            text(2, "s", Some("t1"), "un "),
            text(3, "s", None, "lis"),
            text(4, "s", Some("t1"), "deux"),
            event(5, "s", None, AgentEvent::ClearText),
            text(6, "s", None, "Non"),
        ];
        let out = gathered(events, Some("s"), 0);
        let clear = "String(\"clear_text\")".to_string();
        assert_eq!(texts(&out), [(1, "Je lis".into()), (2, "un deux".into()), (5, clear), (6, "Non".into())]);
    }

    #[test]
    fn only_the_session_on_screen_tells_everything() {
        let signal = |seq, name: &str| Numbered { seq, what: Happening::Signal { name: name.into(), payload: String::new() } };
        let events = vec![
            text(1, "s", None, "déjà dans la session envoyée"),
            text(2, "s", None, "suite"),
            text(3, "autre", None, "secret de polichinelle"),
            event(4, "autre", None, AgentEvent::TurnStart),
            signal(5, "settings"),
            signal(6, "sessions"),
        ];
        let seqs = |shown, floor| gathered(events.clone(), shown, floor).iter().map(|e| e.seq).collect::<Vec<_>>();
        assert_eq!(seqs(Some("s"), 1), [2, 4, 6]);
        assert_eq!(seqs(None, 0), [4, 6]);
    }
}
