//! Résumé du contexte : quand l'historique approche la taille du contexte, les anciens
//! messages sont remplacés (pour le modèle seulement) par un résumé.

use crate::llm;
use crate::tools;
use crate::types::{Message, Settings};
use anyhow::{bail, Result};
use std::fmt::Write as _;
use tokio_util::sync::CancellationToken;

/// Part de la fenêtre de contexte au-delà de laquelle on résume.
pub const THRESHOLD: f64 = 0.75;
/// Nombre de messages récents gardés tels quels.
pub const KEEP_RECENT: usize = 6;

pub fn estimate_tokens(msgs: &[Message]) -> usize {
    msgs.iter()
        .map(|m| {
            let calls: usize = m.tool_calls.iter().map(|t| t.arguments.len() + t.name.len()).sum();
            (m.wire_content().len() + calls) * 10 / 35 + 8
        })
        .sum()
}

/// Où couper : on garde `history[cut..]`. Jamais juste avant un résultat d'outil,
/// pour ne pas le séparer de l'appel qui l'a produit.
pub fn cut_point(history: &[Message], keep: usize) -> Option<usize> {
    if history.len() <= keep + 1 {
        return None;
    }
    let mut cut = history.len() - keep;
    while cut > 0 && history[cut].role == "tool" {
        cut -= 1;
    }
    (cut >= 2).then_some(cut)
}

/// Transcription lisible des messages à résumer.
fn transcript(msgs: &[Message]) -> String {
    let mut out = String::new();
    for m in msgs {
        match m.role.as_str() {
            "user" if m.is_summary == Some(true) => {
                let _ = writeln!(out, "## Earlier summary\n{}\n", m.content);
            }
            "user" => {
                let _ = writeln!(out, "## User\n{}", m.content);
                if !m.attachments.is_empty() {
                    let _ = writeln!(out, "(attached: {})", m.attachments.join(", "));
                }
                out.push('\n');
            }
            "assistant" => {
                if !m.content.trim().is_empty() {
                    let _ = writeln!(out, "## Assistant\n{}\n", m.content.trim());
                }
                for t in &m.tool_calls {
                    let _ = writeln!(out, "## Assistant calls {}({})\n", t.name, tools::clip(&t.arguments, 600));
                }
            }
            "tool" => {
                let name = m.name.as_deref().unwrap_or("tool");
                let _ = writeln!(out, "## Result of {name}\n{}\n", tools::clip(&m.content, 800));
            }
            _ => {}
        }
    }
    out
}

pub async fn summarize(
    http: &reqwest::Client,
    settings: &Settings,
    model: &str,
    msgs: &[Message],
    cancel: &CancellationToken,
) -> Result<String> {
    // La transcription doit elle-même tenir dans le contexte.
    let max_chars = (settings.context_window as usize) * 35 / 10 * 6 / 10;
    let text = tools::clip(&transcript(msgs), max_chars.max(4000));
    let request = vec![
        Message::system(
            "You compress the history of a working session between a user and Willy, a local coding agent. \
             The summary replaces the history, so the agent must be able to continue the work from it alone."
                .into(),
        ),
        Message::user(format!(
            "{text}\n\n---\nWrite the summary of the session above, in the user's language, with these sections:\n\
             1. Requests: what the user asked for, including constraints and preferences.\n\
             2. Facts and decisions: what was learned and decided, with exact file paths, names and values.\n\
             3. Changes made: files created or modified, and their current state.\n\
             4. Current state: what is done, what is in progress, the next step.\n\
             5. Open questions or problems.\n\
             Be factual and dense. At most 600 words. Do not invent anything."
        )),
    ];
    let c = llm::complete(http, settings, model, &request, &[], cancel, |_| {}).await?;
    let summary = c.content.trim().to_string();
    if summary.is_empty() {
        bail!("le modèle n'a pas produit de résumé");
    }
    Ok(summary)
}

pub fn summary_message(summary: &str, covered: usize, until: Option<i64>) -> Message {
    Message {
        role: "user".into(),
        content: format!(
            "[Résumé des {covered} messages précédents de cette session, fait automatiquement pour libérer du contexte]\n\n{summary}"
        ),
        is_summary: Some(true),
        summary_until: until,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ToolCall;

    fn m(role: &str) -> Message {
        Message { role: role.into(), content: "x".repeat(100), ..Default::default() }
    }

    #[test]
    fn cut_never_splits_a_tool_result_from_its_call() {
        let mut call = m("assistant");
        call.tool_calls.push(ToolCall { id: "a".into(), name: "read_file".into(), arguments: "{}".into() });
        let h = vec![m("user"), m("assistant"), m("user"), call, m("tool"), m("tool"), m("assistant"), m("user")];
        // keep=4 tomberait sur un résultat d'outil (index 4) : on recule jusqu'à l'appel.
        assert_eq!(cut_point(&h, 4), Some(3));
        assert_eq!(cut_point(&h, 7), None);
    }
}
