//! Journal des événements de chaque session, pour le superviseur. Les événements sont condensés
//! dès leur arrivée : le texte streamé devient un seul message, les arguments et résultats
//! d'outils sont coupés, une écriture garde son diff. Le superviseur lit peu, donc consomme peu.

use crate::tools;
use crate::types::*;
use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::sync::Mutex;
use tokio::sync::Notify;

/// Entrées gardées par session : au-delà, les plus anciennes sont oubliées.
const MAX_ENTRIES: usize = 2000;
const ARGS_CHARS: usize = 300;
const RESULT_CHARS: usize = 400;
const DIFF_LINES: usize = 80;

#[derive(Clone, Debug)]
pub enum Item {
    TurnStart,
    Supervisor { text: String, origin: String },
    Text { text: String, streaming: bool },
    Reasoning { text: String, streaming: bool },
    ToolCall { id: String, name: String, args: String, diff: Option<String> },
    ToolResult { name: String, content: String, is_error: bool },
    Permission { request_id: String, tool: String, title: String, detail: String },
    PermissionResolved { request_id: String, allowed: bool },
    Plan { items: Vec<TodoItem> },
    Notice { message: String },
    Error { message: String },
    TurnEnd,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub seq: u64,
    /// Id de l'appel `task` pour un sous-agent.
    pub parent: Option<String>,
    /// Id du bot qui parle ; None pour celui qui mène la session.
    pub bot: Option<String>,
    pub item: Item,
}

impl Entry {
    /// Une entrée qui doit rendre la main au superviseur sans attendre.
    pub fn is_decisive(&self) -> bool {
        matches!(self.item, Item::Permission { .. } | Item::TurnEnd | Item::Error { .. })
    }
}

#[derive(Default)]
struct Log {
    next: u64,
    /// Bot de l'événement en cours d'écriture.
    bot: Option<String>,
    entries: VecDeque<Entry>,
}

impl Log {
    fn push(&mut self, parent: Option<String>, item: Item) {
        self.next += 1;
        self.entries.push_back(Entry { seq: self.next, parent, bot: self.bot.clone(), item });
        if self.entries.len() > MAX_ENTRIES {
            self.entries.pop_front();
        }
    }

    /// Le dernier message en cours d'écriture de ce fil (agent principal ou sous-agent).
    fn streaming(&mut self, parent: &Option<String>, reasoning: bool) -> Option<&mut Entry> {
        let last = self.entries.back_mut().filter(|e| e.bot == self.bot)?;
        let open = match &last.item {
            Item::Text { streaming, .. } => *streaming && !reasoning,
            Item::Reasoning { streaming, .. } => *streaming && reasoning,
            _ => false,
        };
        (open && &last.parent == parent).then_some(last)
    }

    /// Ajoute un morceau de texte au message en cours. Il reprend un numéro neuf : un superviseur
    /// qui a déjà lu le début le relit en entier.
    fn append(&mut self, parent: Option<String>, delta: &str, reasoning: bool) {
        self.next += 1;
        let next = self.next;
        if let Some(e) = self.streaming(&parent, reasoning) {
            if let Item::Text { text, .. } | Item::Reasoning { text, .. } = &mut e.item {
                text.push_str(delta);
            }
            e.seq = next;
            return;
        }
        self.next -= 1;
        let text = delta.to_string();
        self.push(parent, if reasoning { Item::Reasoning { text, streaming: true } } else { Item::Text { text, streaming: true } });
    }

    /// Fin d'un message : il n'est plus en cours, et disparaît s'il est vide.
    fn close(&mut self, parent: &Option<String>) {
        let mut empty = Vec::new();
        for (i, e) in self.entries.iter_mut().enumerate().rev().take(4) {
            if &e.parent != parent {
                continue;
            }
            if let Item::Text { text, streaming } | Item::Reasoning { text, streaming } = &mut e.item {
                *streaming = false;
                if text.trim().is_empty() {
                    empty.push(i);
                }
            }
        }
        for i in empty {
            self.entries.remove(i);
        }
    }

    fn tool_name(&self, id: &str) -> String {
        self.entries
            .iter()
            .rev()
            .find_map(|e| match &e.item {
                Item::ToolCall { id: i, name, .. } if i == id => Some(name.clone()),
                _ => None,
            })
            .unwrap_or_default()
    }
}

/// Le journal de toutes les sessions, en mémoire tant que l'app tourne.
#[derive(Default)]
pub struct Journal {
    logs: Mutex<HashMap<String, Log>>,
    /// Réveille les superviseurs qui attendent du nouveau (`willy_wait`).
    pub changed: Notify,
}

impl Journal {
    pub fn record(&self, env: &EventEnvelope) {
        {
            let mut logs = self.logs.lock().unwrap();
            let log = logs.entry(env.session_id.clone()).or_default();
            let parent = env.parent.clone();
            log.bot = env.bot.clone();
            match &env.event {
                AgentEvent::TurnStart => log.push(parent, Item::TurnStart),
                AgentEvent::UserMessage { text, origin: Some(origin), .. } => {
                    log.push(parent, Item::Supervisor { text: text.clone(), origin: origin.clone() })
                }
                AgentEvent::TextDelta { text } => log.append(parent, text, false),
                AgentEvent::ReasoningDelta { text } => log.append(parent, text, true),
                AgentEvent::ClearText => {
                    if let Some(e) = log.streaming(&parent, false)
                        && let Item::Text { text, .. } = &mut e.item
                    {
                        text.clear();
                    }
                }
                AgentEvent::AssistantEnd => log.close(&parent),
                AgentEvent::ToolCall { id, name, arguments } => {
                    let (args, diff) = condense_call(name, arguments);
                    log.push(parent, Item::ToolCall { id: id.clone(), name: name.clone(), args, diff });
                }
                AgentEvent::ToolResult { id, content, is_error, .. } => {
                    let name = log.tool_name(id);
                    let content = tools::clip(content.trim(), RESULT_CHARS);
                    log.push(parent, Item::ToolResult { name, content, is_error: *is_error });
                }
                AgentEvent::PermissionRequest { request_id, tool, title, detail, .. } => log.push(
                    parent,
                    Item::Permission {
                        request_id: request_id.clone(),
                        tool: tool.clone(),
                        title: title.clone(),
                        detail: first_lines(detail, DIFF_LINES),
                    },
                ),
                AgentEvent::PermissionResolved { request_id, allowed } => {
                    log.push(parent, Item::PermissionResolved { request_id: request_id.clone(), allowed: *allowed })
                }
                AgentEvent::Plan { items } => log.push(parent, Item::Plan { items: items.clone() }),
                AgentEvent::Notice { message } => log.push(parent, Item::Notice { message: message.clone() }),
                AgentEvent::Compacted { covered, .. } => log.push(
                    parent,
                    Item::Notice { message: format!("Contexte résumé ({covered} messages remplacés par un résumé).") },
                ),
                AgentEvent::Error { message } => log.push(parent, Item::Error { message: message.clone() }),
                AgentEvent::TurnEnd { .. } => log.push(parent, Item::TurnEnd),
                AgentEvent::Usage { .. }
                | AgentEvent::Stats { .. }
                | AgentEvent::Spent { .. }
                | AgentEvent::PromptProgress { .. }
                | AgentEvent::Title { .. }
                | AgentEvent::Compacting
                | AgentEvent::UserMessage { .. }
                | AgentEvent::Queued { .. }
                | AgentEvent::Round { .. }
                | AgentEvent::Proposal { .. }
                | AgentEvent::Report { .. }
                | AgentEvent::Supervision { .. } => return,
            }
        }
        self.changed.notify_waiters();
    }

    /// Les entrées de numéro `since` ou plus, et le numéro à demander la prochaine fois.
    pub fn since(&self, session: &str, since: u64) -> (Vec<Entry>, u64) {
        let logs = self.logs.lock().unwrap();
        let Some(log) = logs.get(session) else { return (Vec::new(), since.max(1)) };
        // Seule la dernière entrée change de numéro (texte en cours) : l'ordre reste croissant.
        let entries = log.entries.iter().filter(|e| e.seq >= since).cloned().collect();
        (entries, log.next + 1)
    }

    pub fn forget(&self, session: &str) {
        self.logs.lock().unwrap().remove(session);
    }
}

/// Arguments d'un appel coupés ; pour une écriture, le chemin et le diff.
fn condense_call(name: &str, arguments: &str) -> (String, Option<String>) {
    let args = tools::parse_args(arguments).unwrap_or(serde_json::Value::Null);
    match name {
        "write_file" | "edit_file" => {
            let path = args["path"].as_str().unwrap_or("?");
            let (_, detail) = tools::describe(name, &args);
            let size = args["content"].as_str().map(|c| format!(", {} lignes", c.lines().count())).unwrap_or_default();
            (format!("{path}{size}"), Some(first_lines(&detail, DIFF_LINES)))
        }
        _ => (tools::clip(&compact_json(&args, arguments), ARGS_CHARS), None),
    }
}

fn compact_json(args: &serde_json::Value, raw: &str) -> String {
    if args.is_null() { raw.to_string() } else { args.to_string() }
}

fn first_lines(text: &str, n: usize) -> String {
    let total = text.lines().count();
    let mut out: String = text.lines().take(n).collect::<Vec<_>>().join("\n");
    if total > n {
        let _ = write!(out, "\n… ({} lignes de plus)", total - n);
    }
    out
}

/// Les entrées en texte lisible pour le superviseur. La réflexion du modèle n'y est que sur
/// demande. `voice` : le nom d'un bot, pour distinguer qui parle quand ils sont plusieurs.
pub fn render(entries: &[Entry], reasoning: bool, voice: impl Fn(&str) -> String) -> String {
    let mut out = String::new();
    for e in entries {
        let sub = if e.parent.is_some() { "  [sub-agent] " } else { "" };
        let model = speaker(e.bot.as_deref(), &voice);
        let line = match &e.item {
            Item::TurnStart => "turn started".to_string(),
            Item::Supervisor { text, origin } => format!("supervisor ({origin}): {text}"),
            Item::Text { text, streaming } => {
                let more = if *streaming { " […still writing]" } else { "" };
                format!("{model}: {}{more}", text.trim())
            }
            Item::Reasoning { text, .. } => {
                if !reasoning {
                    continue;
                }
                format!("{model} thinking: {}", tools::clip(text.trim(), 1500))
            }
            Item::ToolCall { name, args, diff, .. } => match diff {
                Some(d) if !d.trim().is_empty() => format!("tool {name} {args}\n{}", indent(d)),
                _ => format!("tool {name} {args}"),
            },
            Item::ToolResult { name, content, is_error } => {
                let status = if *is_error { "ERROR" } else { "ok" };
                format!("result {name} ({status}): {content}")
            }
            Item::Permission { request_id, tool, title, detail } => {
                let body = if detail.trim().is_empty() { String::new() } else { format!("\n{}", indent(detail)) };
                format!("PERMISSION REQUEST {request_id} ({tool}): {title}{body}")
            }
            Item::PermissionResolved { request_id, allowed } => {
                format!("permission {request_id}: {}", if *allowed { "allowed" } else { "denied" })
            }
            Item::Plan { items } => {
                let steps: Vec<String> = items
                    .iter()
                    .map(|i| {
                        let mark = match i.status.as_str() {
                            "completed" => "[x]",
                            "in_progress" => "[>]",
                            _ => "[ ]",
                        };
                        format!("{mark} {}", i.content)
                    })
                    .collect();
                format!("plan:\n{}", indent(&steps.join("\n")))
            }
            Item::Notice { message } => format!("notice: {message}"),
            Item::Error { message } => format!("ERROR: {message}"),
            Item::TurnEnd => "turn ended".to_string(),
        };
        let _ = writeln!(out, "#{} {sub}{line}", e.seq);
    }
    out
}

/// Qui parle, pour le superviseur : `model`, avec le nom du bot s'il est connu.
pub fn speaker(bot: Option<&str>, voice: impl Fn(&str) -> String) -> String {
    bot.map_or("model".into(), |bot| format!("model ({})", voice(bot)))
}

fn indent(text: &str) -> String {
    text.lines().map(|l| format!("    {l}")).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(event: AgentEvent) -> EventEnvelope {
        EventEnvelope { session_id: "s".into(), parent: None, bot: None, event }
    }

    /// Ce qui rend la main à un superviseur qui attend.
    #[test]
    fn a_permission_request_is_decisive() {
        let j = Journal::default();
        let (tool, title, detail) = ("bash".into(), "Exécuter une commande".into(), "cargo test".into());
        j.record(&env(AgentEvent::PermissionRequest { request_id: "p1".into(), call: None, tool, title, detail, ordinary: false }));
        assert!(j.since("s", 0).0.iter().all(Entry::is_decisive));
    }

    #[test]
    fn streamed_text_becomes_one_entry_and_tools_are_condensed() {
        let j = Journal::default();
        j.record(&env(AgentEvent::TurnStart));
        for t in ["Je ", "regarde ", "le fichier."] {
            j.record(&env(AgentEvent::TextDelta { text: t.into() }));
        }
        j.record(&env(AgentEvent::AssistantEnd));
        let long = "x".repeat(5000);
        j.record(&env(AgentEvent::ToolCall {
            id: "c1".into(),
            name: "edit_file".into(),
            arguments: serde_json::json!({"path": "a.rs", "old_string": "un", "new_string": "deux"}).to_string(),
        }));
        j.record(&env(AgentEvent::ToolResult { id: "c1".into(), content: long, is_error: false, images: vec![] }));
        // Les mesures n'intéressent pas le superviseur.
        j.record(&env(AgentEvent::Stats { stats: Stats::default() }));

        let (entries, next) = j.since("s", 0);
        assert_eq!(entries.len(), 4, "{entries:?}");
        assert!(
            matches!(&entries[1].item, Item::Text { text, streaming: false } if text == "Je regarde le fichier."),
            "{entries:?}"
        );
        let text = render(&entries, false, |bot| bot.to_string());
        assert!(text.contains("tool edit_file a.rs\n    - un\n    + deux"), "{text}");
        assert!(text.contains("result edit_file (ok)"), "{text}");
        assert!(text.len() < 1200, "résultat coupé : {} caractères", text.len());
        // Rien de neuf depuis `next`.
        assert!(j.since("s", next).0.is_empty());
    }

    #[test]
    fn each_bot_speaks_under_its_name() {
        let j = Journal::default();
        for (bot, text) in [("a", "C'est fait."), ("b", "Non, le test échoue.")] {
            j.record(&EventEnvelope { bot: Some(bot.into()), ..env(AgentEvent::TextDelta { text: text.into() }) });
        }
        let text = render(&j.since("s", 0).0, false, |id| id.to_uppercase());
        assert!(text.contains("model (A): C'est fait.") && text.contains("model (B): Non, le test échoue."), "{text}");
    }

    #[test]
    fn text_still_streaming_is_read_again_in_full() {
        let j = Journal::default();
        j.record(&env(AgentEvent::TextDelta { text: "Début".into() }));
        let (first, next) = j.since("s", 0);
        assert_eq!(first.len(), 1);
        j.record(&env(AgentEvent::TextDelta { text: " et fin.".into() }));
        let (again, _) = j.since("s", next);
        assert_eq!(again.len(), 1);
        assert!(matches!(&again[0].item, Item::Text { text, streaming: true } if text == "Début et fin."), "{again:?}");
    }
}
