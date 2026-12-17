//! Le relais : ce qu'un bot en CLI doit savoir quand il prend (ou reprend) une conversation qui a
//! avancé sans lui, avec d'autres bots. Il garde sa propre conversation et ne voit pas celle de
//! Willy : son prochain message commence donc par un compte rendu de ce qu'il a manqué.
//!
//! Le compte rendu est fabriqué sans modèle, à partir des messages enregistrés : les demandes de
//! l'utilisateur, les réponses de chacun, une ligne par appel d'outil, les fichiers modifiés. L'agent a le
//! dossier sous la main pour le détail. Pas de résumé à attendre, et la bascule marche même quand
//! le serveur du modèle local est arrêté.

use crate::types::{Message, Settings};
use serde_json::Value;
use std::collections::{BTreeSet, HashSet};

/// Taille du compte rendu (hors résumé déjà fait par Willy) : au-delà, le début est omis.
const RELAY_CHARS: usize = 24_000;
/// Ce qui est gardé d'un message de l'utilisateur, d'une réponse, d'une ligne d'outil.
const USER_CHARS: usize = 2_000;
const REPLY_CHARS: usize = 1_500;
const TOOL_CHARS: usize = 200;

pub struct Relay {
    /// Texte à placer avant le message de l'utilisateur.
    pub text: String,
    /// Nombre de messages dont il rend compte.
    pub messages: usize,
}

/// Le relais pour un bot, d'après l'historique de la session (sans le message qui vient d'arriver).
/// `seen` : le dernier message qu'il connaît ; None s'il n'a aucun souvenir de cette conversation.
/// None quand il n'a rien manqué.
pub fn relay(settings: &Settings, history: &[Message], seen: Option<i64>) -> Option<Relay> {
    // Un résumé vaut pour les messages qu'il couvre, pas pour la date où il a été écrit.
    let last = |m: &Message| m.summary_until.or(m.db_id).unwrap_or(0);
    let missed: Vec<&Message> = history.iter().filter(|m| seen.is_none_or(|seen| last(m) > seen)).collect();
    if missed.is_empty() {
        return None;
    }
    let failed: HashSet<&str> =
        missed.iter().filter(|m| m.is_error == Some(true)).filter_map(|m| m.tool_call_id.as_deref()).collect();
    let mut summary = None;
    let mut entries: Vec<String> = Vec::new();
    let mut files: BTreeSet<String> = BTreeSet::new();
    for m in &missed {
        if m.is_summary == Some(true) {
            summary = Some(m.content.clone());
            continue;
        }
        match m.role.as_str() {
            "user" => entries.push(format!("User: {}", crate::tools::clip(&m.content, USER_CHARS))),
            "assistant" => {
                if !m.content.trim().is_empty() {
                    let name = m.bot.as_deref().map_or("Assistant", |b| settings.bot_name(b));
                    entries.push(format!("{name}: {}", crate::tools::clip(m.content.trim(), REPLY_CHARS)));
                }
                for call in &m.tool_calls {
                    let args: Value = serde_json::from_str(&call.arguments).unwrap_or_default();
                    let ok = !failed.contains(call.id.as_str());
                    if ok && matches!(call.name.as_str(), "write_file" | "edit_file")
                        && let Some(path) = args["path"].as_str()
                    {
                        files.insert(path.to_string());
                    }
                    entries.push(tool_line(&call.name, &args, ok));
                }
            }
            _ => {}
        }
    }
    let total = entries.len();
    // Le plus récent compte le plus : on garde la fin, dans la limite de taille.
    let mut kept = 0;
    let mut size = 0;
    for entry in entries.iter().rev() {
        if kept > 0 && size + entry.len() > RELAY_CHARS {
            break;
        }
        size += entry.len();
        kept += 1;
    }
    let mut text = String::from(if seen.is_none() {
        "[Willy] You are taking over a conversation that started without you. What happened so far:\n\n"
    } else {
        "[Willy] Since your last message, this conversation continued without you. What happened meanwhile:\n\n"
    });
    if let Some(summary) = summary {
        text.push_str(&summary);
        text.push_str("\n\n");
    }
    if kept < total {
        text.push_str(&format!("[… {} earlier entries omitted …]\n", total - kept));
    }
    for entry in &entries[total - kept..] {
        text.push_str(entry);
        text.push('\n');
    }
    if !files.is_empty() {
        let list: Vec<&str> = files.iter().map(String::as_str).collect();
        text.push_str(&format!("\nFiles written or edited meanwhile: {}. Read them again before you rely on what you remember.\n", list.join(", ")));
    }
    text.push_str("\n[Willy] End of the account. The user's message:\n\n");
    Some(Relay { text, messages: missed.len() })
}

/// Dit dans le fil que le bot du tour reçoit ce compte rendu.
pub fn announce(ctx: &crate::agent::Ctx, relay: &Relay) {
    let message = format!(
        "{} reçoit avec ton message un compte rendu de ce qui s'est passé sans lui ({} messages).",
        ctx.settings.bot_name(&ctx.bot),
        relay.messages
    );
    ctx.emit(None, crate::types::AgentEvent::Notice { message });
}

/// Un appel d'outil en une ligne : son nom, ce sur quoi il porte, et s'il a échoué.
fn tool_line(name: &str, args: &Value, ok: bool) -> String {
    let about = ["path", "command", "pattern", "query", "description"]
        .iter()
        .find_map(|key| args[key].as_str())
        .map(|s| s.lines().next().unwrap_or_default())
        .unwrap_or_default();
    let line = format!("  → {name} {}", crate::tools::clip(about, TOOL_CHARS));
    if ok { line.trim_end().to_string() } else { format!("{} (failed)", line.trim_end()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ToolCall;

    fn user(text: &str) -> Message {
        Message::user(text.into())
    }
    fn said(text: &str) -> Message {
        Message { role: "assistant".into(), content: text.into(), ..Default::default() }
    }
    fn call(id: &str, name: &str, args: &str) -> Message {
        Message {
            role: "assistant".into(),
            tool_calls: vec![ToolCall { id: id.into(), name: name.into(), arguments: args.into() }],
            ..Default::default()
        }
    }
    fn by(bot: &str, m: Message) -> Message {
        Message { bot: Some(bot.into()), ..m }
    }
    /// L'historique tel que la base le rend : chaque message a son id, à partir de 1.
    fn relay(mut history: Vec<Message>, seen: Option<i64>) -> Option<Relay> {
        for (i, m) in history.iter_mut().enumerate() {
            m.db_id.get_or_insert(i as i64 + 1);
        }
        super::relay(&Settings::default(), &history, seen)
    }

    /// L'agent reçoit ce qui s'est passé depuis son dernier message, pas ce qu'il sait déjà.
    #[test]
    fn the_relay_covers_what_the_agent_missed() {
        let history = vec![
            user("Trouve le bug"),
            by("leza", said("C'est dans parse.rs.")),
            user("Corrige-le"),
            by("zabrico", said("Je corrige.")),
            call("t1", "edit_file", r#"{"path":"src/parse.rs","old_string":"a","new_string":"b"}"#),
            Message::tool_result("t1", "edit_file", "ok".into(), false),
            call("t2", "bash", r#"{"command":"cargo test\necho fin"}"#),
            Message::tool_result("t2", "bash", "1 test failed".into(), true),
            call("t3", "edit_file", r#"{"path":"src/lexer.rs","old_string":"a","new_string":"b"}"#),
            Message::tool_result("t3", "edit_file", "old_string introuvable".into(), true),
            said("Un test échoue encore."),
        ];
        let relay = relay(history, Some(2)).unwrap();
        assert_eq!(relay.messages, 9);
        let text = &relay.text;
        assert!(text.starts_with("[Willy] Since your last message"), "{text}");
        assert!(!text.contains("Trouve le bug") && !text.contains("C'est dans parse.rs"), "{text}");
        for expected in [
            "User: Corrige-le",
            "Zabrico: Je corrige.",
            "  → edit_file src/parse.rs\n",
            "  → bash cargo test (failed)",
            "  → edit_file src/lexer.rs (failed)",
            "Assistant: Un test échoue encore.",
            // Seuls les fichiers réellement modifiés sont annoncés.
            "Files written or edited meanwhile: src/parse.rs. Read",
        ] {
            assert!(text.contains(expected), "il manque « {expected} » dans :\n{text}");
        }
        assert!(text.ends_with("The user's message:\n\n"), "{text}");
    }

    #[test]
    fn an_agent_that_missed_nothing_gets_no_relay() {
        let history = vec![user("Bonjour"), by("leza", said("Bonjour."))];
        assert!(relay(history, Some(2)).is_none());
        assert!(relay(vec![], None).is_none());
    }

    /// Un agent qui n'a jamais participé reçoit toute la conversation, résumé de Willy compris.
    #[test]
    fn a_newcomer_gets_the_whole_conversation_and_its_summary() {
        let summary = crate::compact::summary_message("Le projet est un analyseur.", "", 40, Some(7));
        let history = vec![
            Message { db_id: Some(10), ..summary },
            Message { db_id: Some(8), ..user("Ajoute les tests") },
            Message { db_id: Some(9), ..by("pelikan", said("Fait.")) },
        ];
        // Il connaît ce que le résumé couvre : seule la suite lui manque, même écrite avant ce résumé.
        let rest = relay(history.clone(), Some(7)).unwrap();
        assert!(rest.text.starts_with("[Willy] Since your last message") && !rest.text.contains("analyseur"), "{}", rest.text);
        let relay = relay(history, None).unwrap();
        assert!(relay.text.starts_with("[Willy] You are taking over"), "{}", relay.text);
        assert!(relay.text.contains("Le projet est un analyseur.") && relay.text.contains("pelikan: Fait."), "{}", relay.text);
    }

    /// Une longue suite est coupée par le début : la fin, la plus utile, reste entière.
    #[test]
    fn a_long_account_keeps_its_end() {
        let mut history = vec![user("Première demande")];
        for i in 0..200 {
            history.push(said(&format!("Étape {i} : {}", "x".repeat(400))));
        }
        history.push(user("Dernière demande"));
        let relay = relay(history, None).unwrap();
        assert!(relay.text.len() < RELAY_CHARS + 1_000, "{}", relay.text.len());
        assert!(relay.text.contains("earlier entries omitted") && !relay.text.contains("Première demande"));
        assert!(relay.text.contains("Étape 199") && relay.text.contains("User: Dernière demande"));
    }
}
