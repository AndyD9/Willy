//! Appels d'outil écrits dans le texte de la réponse au lieu du champ prévu.

use super::new_call_id;
use crate::types::ToolCall;
use regex::Regex;
use serde_json::{json, Value};
use std::sync::LazyLock;

static TOOL_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<tool_call>\s*(\{.*?\})\s*</tool_call>").unwrap());

/// Beaucoup de petits modèles écrivent l'appel d'outil dans le texte au lieu
/// d'utiliser le champ prévu. On le récupère ici.
pub fn extract_inline_tool_calls(content: &str, names: &[String]) -> Vec<ToolCall> {
    let mut candidates: Vec<String> = TOOL_TAG.captures_iter(content).map(|c| c[1].to_string()).collect();
    if candidates.is_empty() {
        let t = content
            .trim()
            .trim_start_matches("```json")
            .trim_start_matches("```")
            .trim_end_matches("```")
            .trim();
        if t.starts_with('{') && t.ends_with('}') {
            candidates.push(t.to_string());
        }
    }
    candidates
        .iter()
        .filter_map(|c| {
            let v: Value = serde_json::from_str(c).ok()?;
            let name = v["name"].as_str()?;
            if !names.iter().any(|n| n == name) {
                return None;
            }
            let args = v.get("arguments").or_else(|| v.get("parameters")).cloned().unwrap_or(json!({}));
            let arguments = match args {
                Value::String(s) => s,
                other => other.to_string(),
            };
            Some(ToolCall { id: new_call_id(), name: name.to_string(), arguments })
        })
        .collect()
}
