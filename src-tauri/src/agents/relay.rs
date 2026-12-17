//! Ce qu'un bot sait de ce que les autres ont dit et fait dans la session.
//!
//! - Un bot en CLI tient sa propre conversation et ne voit pas celle de Willy : son prochain message
//!   commence par un compte rendu de ce qu'il a manqué (`relay`).
//! - Un bot à modèle relit la session à chaque tour : il y trouve ses propres messages tels quels, et
//!   ceux des autres signés, comme dans ce compte rendu (`view`). Laissés tels quels, il les prendrait
//!   pour les siens, outils compris.
//!
//! Les deux sont fabriqués sans modèle, à partir des messages enregistrés : les demandes de
//! l'utilisateur, les réponses de chacun, une ligne par appel d'outil, les fichiers modifiés. Les bots
//! ont le dossier sous la main pour le détail. Pas de résumé à attendre, et la bascule marche même
//! quand le serveur du modèle local est arrêté.

use crate::types::{Message, Settings, REPORT_TAG};
use serde_json::Value;
use std::collections::{BTreeSet, HashSet};

/// Taille du compte rendu (hors résumé déjà fait par Willy) : au-delà, le début est omis.
const RELAY_CHARS: usize = 40_000;
/// Ce qui est gardé d'un ancien message de l'utilisateur, d'une réponse, d'une ligne d'outil.
const USER_CHARS: usize = 2_000;
const REPLY_CHARS: usize = 6_000;
const TOOL_CHARS: usize = 200;

/// En tête de ce que les autres ont dit, dans la conversation d'un bot à modèle.
const OTHERS_SPOKE: &str = "[Willy] Said here by others, each voice signed (lines with → are what they did with their own tools):\n";

pub struct Relay {
    /// Texte à placer avant le message de l'utilisateur.
    pub text: String,
    /// Nombre de messages dont il rend compte.
    pub messages: usize,
    /// Le bot n'avait aucun souvenir de cette conversation.
    pub newcomer: bool,
}

/// Des messages mis en lignes, chaque voix signée.
#[derive(Default)]
struct Account {
    entries: Vec<String>,
    /// Fichiers écrits ou modifiés par des bots.
    files: BTreeSet<String>,
}

impl Account {
    fn add(&mut self, settings: &Settings, m: &Message, failed: &HashSet<&str>, user_chars: usize) {
        match m.role.as_str() {
            "user" => {
                if m.report.is_some() {
                    self.entries.push(format!("{REPORT_TAG}\n{}", m.content));
                    return;
                }
                let who = m.origin.as_deref().unwrap_or("User");
                let files = if m.attachments.is_empty() { String::new() } else { format!("\n(attached: {})", m.attachments.join(", ")) };
                self.entries.push(format!("{who}: {}{files}", crate::tools::clip(&m.content, user_chars)));
            }
            "assistant" => {
                if !m.content.trim().is_empty() {
                    let name = m.bot.as_deref().map_or("Assistant", |b| settings.bot_name(b));
                    self.entries.push(format!("{name}: {}", crate::tools::clip(m.content.trim(), REPLY_CHARS)));
                }
                for call in &m.tool_calls {
                    let args: Value = serde_json::from_str(&call.arguments).unwrap_or_default();
                    let ok = !failed.contains(call.id.as_str());
                    if ok && matches!(call.name.as_str(), "write_file" | "edit_file")
                        && let Some(path) = args["path"].as_str()
                    {
                        self.files.insert(path.to_string());
                    }
                    self.entries.push(tool_line(&call.name, &args, ok));
                }
            }
            _ => {}
        }
    }

    fn files_note(&self) -> Option<String> {
        let list: Vec<&str> = self.files.iter().map(String::as_str).collect();
        (!list.is_empty()).then(|| {
            format!("Files written or edited meanwhile: {}. Read them again before you rely on what you remember.", list.join(", "))
        })
    }
}

/// Les appels d'outils qui ont échoué ou ont été refusés.
fn failed_calls<'a>(messages: impl Iterator<Item = &'a Message>) -> HashSet<&'a str> {
    messages.filter(|m| m.is_error == Some(true)).filter_map(|m| m.tool_call_id.as_deref()).collect()
}

/// Le relais pour un bot en CLI, d'après l'historique de la session (sans le message qui vient
/// d'arriver). `seen` : le dernier message qu'il connaît ; None s'il n'a aucun souvenir de cette
/// conversation. None quand il n'a rien manqué.
pub fn relay(settings: &Settings, history: &[Message], seen: Option<i64>) -> Option<Relay> {
    // Un résumé vaut pour les messages qu'il couvre, pas pour la date où il a été écrit.
    let last = |m: &Message| m.summary_until.or(m.db_id).unwrap_or(0);
    let missed: Vec<&Message> = history.iter().filter(|m| seen.is_none_or(|seen| last(m) > seen)).collect();
    if missed.is_empty() {
        return None;
    }
    let failed = failed_calls(missed.iter().copied());
    // La dernière demande est celle à laquelle on répond : elle passe en entier.
    let latest = missed.iter().rposition(|m| m.is_from_user());
    let mut summary = None;
    let mut account = Account::default();
    for (i, m) in missed.iter().enumerate() {
        if m.is_summary == Some(true) {
            summary = Some(m.content.clone());
        } else {
            account.add(settings, m, &failed, if Some(i) == latest { RELAY_CHARS } else { USER_CHARS });
        }
    }
    let entries = &account.entries;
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
        "[Willy] You are joining a conversation that started without you. What happened so far:\n\n"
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
    if let Some(files) = account.files_note() {
        text.push_str(&format!("\n{files}\n"));
    }
    text.push_str("\n[Willy] End of the account.\n\n");
    Some(Relay { text, messages: missed.len(), newcomer: seen.is_none() })
}

/// Dit dans le fil qu'un bot qui n'avait rien suivi reçoit ce compte rendu. Ensuite il est de la
/// conversation : ce qu'il a manqué entre deux réponses lui parvient sans qu'on le répète.
pub fn announce(ctx: &crate::agent::Ctx, relay: &Relay) {
    if !relay.newcomer {
        return;
    }
    let message = format!(
        "{} arrive dans la conversation : Willy lui envoie le compte rendu de ce qui précède ({} messages).",
        ctx.settings.bot_name(&ctx.bot),
        relay.messages
    );
    ctx.emit(None, crate::types::AgentEvent::Notice { message });
}

/// La session telle que la lit un bot à modèle : chaque suite de messages où d'autres bots ont parlé
/// devient un seul message, signé, avec ceux de l'utilisateur qui s'y mêlent, et qui finit par dire au
/// bot que c'est à lui si un autre a parlé le dernier. Tout se déduit des messages enregistrés : le
/// début ne change pas d'un tour à l'autre, et le serveur retrouve son cache.
pub fn view(settings: &Settings, bot: &str, history: Vec<Message>) -> Vec<Message> {
    let other = |m: &Message| m.role != "user" && m.bot.as_deref().is_some_and(|by| by != bot);
    // Willy est seul dans ses conversations ; les plus anciennes sont signées Zabrico.
    if bot == crate::bots::WILLY || !history.iter().any(other) {
        return history;
    }
    let failed: HashSet<String> = failed_calls(history.iter()).into_iter().map(String::from).collect();
    let failed: HashSet<&str> = failed.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    let mut run: Vec<Message> = Vec::new();
    for m in history {
        // Un résumé vaut pour tout le monde, et reste à part.
        if other(&m) || (m.role == "user" && m.is_summary != Some(true)) {
            run.push(m);
        } else {
            close(&mut out, &mut run, &other, settings, bot, &failed);
            out.push(m);
        }
    }
    close(&mut out, &mut run, &other, settings, bot, &failed);
    out
}

/// Ajoute à `out` la suite `run` : telle quelle si l'utilisateur y est seul, sinon en un message.
fn close(out: &mut Vec<Message>, run: &mut Vec<Message>, other: &impl Fn(&Message) -> bool, settings: &Settings, bot: &str, failed: &HashSet<&str>) {
    if !run.iter().any(other) {
        out.append(run);
        return;
    }
    let words = run.last().filter(|m| other(m)).map(|_| {
        let called = |m: &&Message| {
            let me = settings.bot(bot).into_iter().collect::<Vec<_>>();
            m.role == "assistant" && m.tool_calls.is_empty() && !crate::rounds::cited(&m.content, &me).is_empty()
        };
        let by = run.iter().rev().find(called).and_then(|m| m.bot.as_deref());
        format!("\n{}", crate::rounds::your_turn(settings, by))
    });
    let mut account = Account::default();
    let mut merged = Message { role: "user".into(), ..Default::default() };
    for m in run.drain(..) {
        account.add(settings, &m, failed, usize::MAX);
        // L'id du dernier : un résumé qui couvre ce message couvre tous ceux qu'il réunit.
        merged.db_id = m.db_id;
        if m.role == "user" {
            merged.images.extend(m.images);
            merged.look = merged.look.max(m.look);
            merged.image_tokens += m.image_tokens;
            if let Some(context) = m.context {
                merged.context = Some(merged.context.map_or(context.clone(), |c| format!("{c}\n\n{context}")));
            }
        }
    }
    let files = account.files_note();
    merged.content = std::iter::once(OTHERS_SPOKE.to_string()).chain(account.entries).chain(files).chain(words).collect::<Vec<_>>().join("\n");
    out.push(merged);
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
        assert!(text.ends_with("End of the account.\n\n"), "{text}");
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
        assert!(relay.text.starts_with("[Willy] You are joining"), "{}", relay.text);
        assert!(relay.text.contains("Le projet est un analyseur.") && relay.text.contains("Pélikan: Fait."), "{}", relay.text);
    }

    /// Une longue suite est coupée par le début : la fin, la plus utile, reste entière.
    #[test]
    fn a_long_account_keeps_its_end() {
        let mut history = vec![user("Première demande")];
        for i in 0..200 {
            history.push(said(&format!("Étape {i} : {}", "x".repeat(800))));
        }
        history.push(user("Dernière demande"));
        let relay = relay(history, None).unwrap();
        assert!(relay.text.len() < RELAY_CHARS + 1_000, "{}", relay.text.len());
        assert!(relay.text.contains("earlier entries omitted") && !relay.text.contains("Première demande"));
        assert!(relay.text.contains("Étape 199") && relay.text.contains("User: Dernière demande"));
    }

    /// Un bot à modèle relit ses messages tels quels ; ceux des autres lui arrivent signés, en un seul
    /// message avec ceux de l'utilisateur, et leurs outils ne passent pas pour les siens.
    #[test]
    fn a_model_reads_its_own_messages_and_the_others_signed() {
        let mut history = vec![
            by("zabrico", said("Je lis.")),
            user("@Léza corrige"),
            by("leza", said("Je corrige.")),
            by("leza", call("t1", "edit_file", r#"{"path":"src/a.rs"}"#)),
            by("leza", Message::tool_result("t1", "edit_file", "ok".into(), false)),
            by("leza", said("@Zabrico relis.")),
            Message { attachments: vec!["b.rs".into()], context: Some("contenu de b.rs".into()), ..user("Et toi ?") },
            by("zabrico", said("Relu.")),
            user("Merci"),
        ];
        for (i, m) in history.iter_mut().enumerate() {
            m.db_id = Some(i as i64 + 1);
        }
        let settings = Settings::default();
        let seen = view(&settings, "zabrico", history.clone());
        let shape: Vec<(&str, Option<i64>)> = seen.iter().map(|m| (m.role.as_str(), m.db_id)).collect();
        assert_eq!(shape, [("assistant", Some(1)), ("user", Some(7)), ("assistant", Some(8)), ("user", Some(9))]);
        assert_eq!(
            seen[1].content,
            format!(
                "{OTHERS_SPOKE}\nUser: @Léza corrige\nLéza: Je corrige.\n  → edit_file src/a.rs\nLéza: @Zabrico relis.\n\
                 User: Et toi ?\n(attached: b.rs)\nFiles written or edited meanwhile: src/a.rs. Read them again before \
                 you rely on what you remember."
            )
        );
        assert_eq!(seen[1].context.as_deref(), Some("contenu de b.rs"));
        assert_eq!(seen[3].content, "Merci");
        // Un tour de plus ne change rien à ce qui précède ; un autre bot a parlé le dernier : c'est à lui.
        history.push(by("leza", said("De rien.")));
        let next = view(&settings, "zabrico", history.clone());
        assert_eq!(next[1].content, seen[1].content);
        assert!(next[3].content.ends_with("It is your turn: the user asked you too. You have read the answers given before yours: \
            add what is missing or wrong, without repeating them."), "{}", next[3].content);
        history.push(by("leza", said("@Zabrico, un dernier avis ?")));
        let called = view(&settings, "zabrico", history.clone());
        assert!(called[3].content.ends_with("It is your turn: Léza called you in its last answer. Reply to it."), "{}", called[3].content);
        // Sa réponse donnée, ces mots restent où ils étaient.
        history.push(by("zabrico", said("Rien à redire.")));
        assert_eq!(view(&settings, "zabrico", history)[3].content, called[3].content);
        // Seul avec l'utilisateur, il lit la session telle quelle.
        let alone = vec![user("Un"), by("zabrico", said("Deux"))];
        assert_eq!(view(&settings, "zabrico", alone).len(), 2);
    }
}
