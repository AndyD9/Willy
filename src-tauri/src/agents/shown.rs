//! Ce que le fil montre d'un tour, en une ligne par événement : pour les tests des agents CLI, sur
//! toutes les plateformes.

use super::reply::Step;
use crate::types::AgentEvent;

pub fn kind(event: &AgentEvent) -> String {
    match event {
        AgentEvent::TextDelta { text } => format!("text {text}"),
        AgentEvent::ReasoningDelta { text } => format!("reasoning {text}"),
        AgentEvent::AssistantEnd => "end".into(),
        AgentEvent::ToolCall { name, arguments, .. } => format!("call {name} {arguments}"),
        AgentEvent::ToolResult { content, is_error, .. } => format!("result {is_error} {content}"),
        AgentEvent::Notice { message } => format!("notice {message}"),
        AgentEvent::Error { message } => format!("Error {message}"),
        AgentEvent::UserMessage { text, .. } => format!("user {text}"),
        AgentEvent::TurnEnd { outcome, next } => format!("TurnEnd {outcome:?} {next}"),
        other => format!("{other:?}"),
    }
}

pub fn shown(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .flat_map(|s| match s {
            Step::Keep(pictures) => vec![format!("keep {}", pictures.len())],
            Step::Emit(event) => vec![kind(event)],
            Step::Store(m, event) => {
                let calls: String = m.tool_calls.iter().map(|c| format!("[{}]", c.name)).collect();
                vec![format!("store {} {}{calls}", m.role, m.content), kind(event)]
            }
            Step::Plan(items) => {
                vec![format!("plan {}", items.iter().map(|i| format!("{}:{}", i.content, i.status)).collect::<Vec<_>>().join(","))]
            }
        })
        .collect()
}
