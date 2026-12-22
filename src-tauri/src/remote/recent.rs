//! L'accueil du téléphone : ce que fait Willy, ce qu'il a fini, et s'il peut travailler.

use crate::llm;
use crate::objectives;
use crate::state::AppState;
use crate::store::{ASSISTANT_PROJECT, LastWord};
use crate::types::{Outcome, RoleName};
use anyhow::Result;
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use willy_remote::protocol::{BotFace, Doing, MacStatus, Recent};

/// Sessions au plus : un accueil n'en montre pas davantage, « Toutes les conversations » a le reste.
const MOST: usize = 50;
/// Une réponse plus longue perd son milieu, en caractères : son début la résume, sa fin demande.
const SAID_HEAD: usize = 1500;
const SAID_TAIL: usize = 500;
/// Texte au plus dans les arguments d'un outil.
const ARGUMENT: usize = 200;
/// Temps laissé au serveur de modèles pour répondre.
const PATIENCE: Duration = Duration::from_secs(5);

pub(super) async fn mac_status(state: &AppState) -> Result<MacStatus> {
    let settings = state.store.settings()?;
    let (server, model) = settings.role_target(RoleName::Main);
    let asked = tokio::time::timeout(PATIENCE, llm::list_models(&state.http, &server)).await;
    let ready = matches!(asked, Ok(Ok(models)) if !models.is_empty());
    let bots = settings.bots.into_iter().map(|b| BotFace { id: b.id, name: b.name, color: b.color, icon: b.icon }).collect();
    Ok(MacStatus { model, ready, permission_mode: settings.permission_mode, bots })
}

pub(super) fn list(state: &Arc<AppState>, since: i64) -> Result<Vec<Recent>> {
    let mut projects = state.store.projects()?;
    projects.push(state.assistant_project()?);
    let running: HashSet<String> = state.running().into_iter().collect();
    let live = |o: &objectives::Objective| o.state != objectives::State::Done;
    let objectives: HashSet<String> = state.objectives.list(&state.data_dir).into_iter().filter(live).map(|o| o.session_id).collect();
    let mut found = vec![];
    for project in projects {
        let name = if project.id == ASSISTANT_PROJECT { "Assistant".to_string() } else { project.name };
        let wanted = state.store.sessions(&project.id)?.into_iter();
        found.extend(
            wanted.filter(|s| s.updated_at > since || running.contains(&s.id) || objectives.contains(&s.id)).map(|s| (name.clone(), s)),
        );
    }
    // Ce qui tourne ou se suit d'abord : la limite ne doit pas le cacher.
    found.sort_by_key(|(_, s)| (!running.contains(&s.id), !objectives.contains(&s.id), -s.updated_at));
    found.truncate(MOST);
    found
        .into_iter()
        .map(|(project, session)| {
            let running = running.contains(&session.id);
            let (mut outcome, error) = state.feed.ending(&session.id);
            let said = match state.store.last_word(&session.id)? {
                LastWord::Agent(text) => Some(shortened(&text)),
                // Willy s'est fermé pendant le tour : personne n'a pu dire comment il a fini.
                LastWord::User => {
                    outcome = outcome.or(Some(Outcome::Stopped));
                    None
                }
                LastWord::Nobody => None,
            };
            Ok(Recent {
                project,
                running,
                doing: state.feed.doing(&session.id).filter(|_| running).map(|(tool, args)| Doing { tool, arguments: brief(&args) }),
                outcome: outcome.filter(|_| !running).map(|o| word(o).to_string()),
                error: error.filter(|_| !running),
                said,
                session: serde_json::to_value(session)?,
            })
        })
        .collect()
}

fn word(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Done => "done",
        Outcome::Failed => "failed",
        Outcome::Stopped => "stopped",
    }
}

fn shortened(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= SAID_HEAD + SAID_TAIL {
        return text.into();
    }
    let part = |c: &[char]| c.iter().collect::<String>();
    format!("{}…\n\n…{}", part(&chars[..SAID_HEAD]), part(&chars[chars.len() - SAID_TAIL..]))
}

/// Les arguments d'un outil, assez courts pour dire ce qu'il fait depuis une autre session.
pub(super) fn brief(arguments: &str) -> String {
    let Ok(Value::Object(all)) = serde_json::from_str(arguments) else { return "{}".into() };
    let short = all.into_iter().filter_map(|(key, value)| match value {
        Value::String(s) if s.chars().nth(ARGUMENT).is_some() => {
            Some((key, Value::String(s.chars().take(ARGUMENT).chain(['…']).collect())))
        }
        Value::Array(_) | Value::Object(_) => None,
        other => Some((key, other)),
    });
    Value::Object(short.collect::<Map<_, _>>()).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_long_answer_keeps_its_first_and_last_words() {
        let long = format!("En bref : fini.{}Je publie ?", "é".repeat(5000));
        let short = shortened(&long);
        assert!(short.starts_with("En bref : fini.") && short.ends_with("Je publie ?"));
        assert!(short.chars().count() < 2100);
        assert_eq!(shortened("court"), "court");
    }

    #[test]
    fn arguments_say_what_a_tool_does_without_their_bulk() {
        let args = json!({"path": "a.rs", "content": "x".repeat(9000), "line": 3, "todos": [1, 2]}).to_string();
        let short: Value = serde_json::from_str(&brief(&args)).unwrap();
        assert_eq!((&short["path"], &short["line"]), (&json!("a.rs"), &json!(3)));
        assert_eq!(short["content"].as_str().unwrap().chars().count(), ARGUMENT + 1);
        assert!(short.get("todos").is_none());
        assert_eq!(brief("pas du JSON"), "{}");
    }
}
