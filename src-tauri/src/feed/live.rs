//! Ce qu'une session a de visible sans que ce soit en base. Gardé sous forme d'événements, que le
//! client rejoue après les messages enregistrés : il n'a qu'une façon de construire son fil.

use crate::types::*;

struct Writing {
    parent: Option<String>,
    bot: Option<String>,
    reasoning: String,
    text: String,
}

#[derive(Default)]
pub struct Live {
    /// Les bots qui suivent celui du tour.
    round: Option<EventEnvelope>,
    /// Outils en route.
    calls: Vec<EventEnvelope>,
    /// Résumés du contexte en cours.
    compacting: Vec<EventEnvelope>,
    /// Réponses en cours d'écriture, une par fil (agent principal, sous-agents).
    writing: Vec<Writing>,
    /// Demandes d'accord sans réponse.
    asks: Vec<EventEnvelope>,
    /// Erreur qui a arrêté le dernier tour : elle n'est enregistrée nulle part ailleurs.
    error: Option<EventEnvelope>,
    /// Dernier outil lancé par le fil principal, même fini.
    pub doing: Option<(String, String)>,
    /// Comment le dernier tour s'est fini.
    outcome: Option<Outcome>,
}

fn call_id(env: &EventEnvelope) -> &str {
    if let AgentEvent::ToolCall { id, .. } = &env.event { id } else { "" }
}

fn request_of(env: &EventEnvelope) -> &str {
    if let AgentEvent::PermissionRequest { request_id, .. } = &env.event { request_id } else { "" }
}

impl Live {
    pub fn record(&mut self, env: &EventEnvelope) {
        match &env.event {
            AgentEvent::TurnStart => *self = Live::default(),
            AgentEvent::TurnEnd { outcome, .. } => *self = Live { error: self.error.take(), outcome: Some(*outcome), ..Live::default() },
            AgentEvent::TextDelta { text } => self.writing(env).text.push_str(text),
            AgentEvent::ReasoningDelta { text } => self.writing(env).reasoning.push_str(text),
            AgentEvent::ClearText => self.writing(env).text.clear(),
            AgentEvent::AssistantEnd => self.writing.retain(|w| w.parent != env.parent),
            AgentEvent::ToolCall { name, arguments, .. } => {
                if env.parent.is_none() {
                    self.doing = Some((name.clone(), arguments.clone()));
                }
                self.calls.push(env.clone());
            }
            AgentEvent::ToolResult { id, .. } => {
                self.calls.retain(|c| call_id(c) != id);
                // Un sous-agent arrêté en pleine phrase ne la finira pas.
                self.writing.retain(|w| w.parent.as_ref() != Some(id));
            }
            AgentEvent::Compacting => self.compacting.push(env.clone()),
            AgentEvent::Compacted { .. } => self.compacting.retain(|c| c.parent != env.parent),
            AgentEvent::PermissionRequest { .. } => self.asks.push(env.clone()),
            AgentEvent::PermissionResolved { request_id, .. } => self.asks.retain(|a| request_of(a) != request_id),
            AgentEvent::Round { .. } => self.round = Some(env.clone()),
            AgentEvent::Error { .. } => self.error = Some(env.clone()),
            _ => {}
        }
    }

    fn writing(&mut self, env: &EventEnvelope) -> &mut Writing {
        let at = self.writing.iter().position(|w| w.parent == env.parent).unwrap_or_else(|| {
            let (parent, bot) = (env.parent.clone(), env.bot.clone());
            self.writing.push(Writing { parent, bot, reasoning: String::new(), text: String::new() });
            self.writing.len() - 1
        });
        &mut self.writing[at]
    }

    /// Les événements qui refont cet état, le texte en un seul morceau par réponse.
    pub fn replay(&self, session: &str) -> Vec<EventEnvelope> {
        let mut out: Vec<EventEnvelope> = self.round.iter().chain(&self.calls).chain(&self.compacting).cloned().collect();
        for w in &self.writing {
            let mut push =
                |event| out.push(EventEnvelope { session_id: session.into(), parent: w.parent.clone(), bot: w.bot.clone(), event });
            if !w.reasoning.is_empty() {
                push(AgentEvent::ReasoningDelta { text: w.reasoning.clone() });
            }
            if !w.text.is_empty() {
                push(AgentEvent::TextDelta { text: w.text.clone() });
            }
        }
        out.extend(self.asks.iter().chain(&self.error).cloned());
        out
    }

    pub fn waiting(&self) -> impl Iterator<Item = &EventEnvelope> {
        self.asks.iter()
    }

    pub fn asks(&self) -> Vec<String> {
        self.asks.iter().map(|a| request_of(a).to_string()).collect()
    }

    pub fn open_call(&self, parent: Option<&str>) -> Option<String> {
        self.calls.iter().rev().find(|c| c.parent.as_deref() == parent).map(|c| call_id(c).to_string())
    }

    pub fn ending(&self) -> (Option<Outcome>, Option<String>) {
        let error =
            self.error.as_ref().and_then(|e| if let AgentEvent::Error { message } = &e.event { Some(message.clone()) } else { None });
        (self.outcome, error)
    }

    pub fn clear_error(&mut self) {
        self.error = None;
    }
}
