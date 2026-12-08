//! Client LLM en streaming : API native Ollama, ou API compatible OpenAI
//! (llama.cpp server, LM Studio, vLLM, Jan…).
//!
//! Chaque client (`openai`, `ollama`) ne connaît que son format : requête, décodage des
//! lignes du flux. Garde-fous de boucle, coupe et assemblage de la réponse sont communs
//! (`stream`).

mod inline;
mod ollama;
mod openai;
mod server;
mod stream;

pub use inline::extract_inline_tool_calls;
pub use server::{list_models, server_info, sync_servers, ServerInfo};

use crate::types::{Endpoint, Message, Stats, ToolCall};
use anyhow::{bail, Result};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

pub enum Delta {
    Text(String),
    Reasoning(String),
    /// llama.cpp : avancement de la lecture du prompt (tokens lus, total, repris du cache).
    Progress { processed: u64, total: u64, cache: u64 },
}

pub struct Completion {
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub prompt_tokens: Option<u64>,
    pub stats: Stats,
    /// Le modèle répétait le même passage : le flux a été coupé (le texte s'arrête avant la
    /// répétition, les appels d'outil sont abandonnés).
    pub looped: Option<Looped>,
    /// La réponse a atteint la limite de tokens (`max_tokens`).
    pub truncated: bool,
}

/// Où la boucle a été repérée.
#[derive(Debug, Clone, PartialEq)]
pub enum Looped {
    Text,
    Reasoning,
    /// Arguments de l'appel à cet outil.
    ToolArgs(String),
}

pub async fn complete(
    http: &reqwest::Client,
    ep: &Endpoint,
    messages: &[Message],
    tools: &[Value],
    cancel: &CancellationToken,
    on_delta: impl FnMut(Delta),
) -> Result<Completion> {
    if ep.model.trim().is_empty() {
        bail!("aucun modèle choisi : ouvre les réglages");
    }
    if ep.provider == "ollama" {
        ollama::complete(http, ep, messages, tools, cancel, on_delta).await
    } else {
        openai::complete(http, ep, messages, tools, cancel, on_delta).await
    }
}

/// llama.cpp n'a pas su lire la sortie du modèle (appel d'outil mal formé) : l'erreur est
/// due au tirage, une nouvelle génération passe en général.
pub fn is_parse_failure(e: &anyhow::Error) -> bool {
    let s = format!("{e:#}");
    s.contains("does not match the expected") || s.contains("Failed to parse")
}

fn new_call_id() -> String {
    format!("call_{}", &uuid::Uuid::new_v4().simple().to_string()[..12])
}

fn base(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

fn with_auth(req: reqwest::RequestBuilder, key: &str) -> reqwest::RequestBuilder {
    if key.trim().is_empty() {
        req
    } else {
        req.bearer_auth(key.trim())
    }
}

async fn check_status(resp: reqwest::Response) -> Result<reqwest::Response> {
    if resp.status().is_success() {
        return Ok(resp);
    }
    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        bail!("clé d'API refusée ou manquante (401) : renseigne-la dans les réglages");
    }
    let body = resp.text().await.unwrap_or_default();
    bail!("le serveur du modèle a répondu {status} : {}", body.chars().take(600).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nécessite un serveur de modèles local (voir types::test_settings) : `cargo test -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn tool_call_against_local_server() {
        let http = reqwest::Client::new();
        let specs = crate::tools::specs(true);
        let names: Vec<String> = specs.iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect();
        let s = crate::types::test_settings();
        let ep = s.endpoint(crate::types::RoleName::Main);
        let (provider, model) = (ep.provider.clone(), ep.model.clone());
        {
            assert!(list_models(&http, &s.servers[0]).await.unwrap().iter().any(|m| m == &model), "{provider}: modèle absent");
            let msgs = vec![
                Message::system("You are a coding agent. Use the tools.".into()),
                Message::user("List the files in the project folder.".into()),
            ];
            let mut streamed = String::new();
            let c = complete(&http, &ep, &msgs, &specs, &CancellationToken::new(), |d| {
                if let Delta::Text(t) = d { streamed.push_str(&t) }
            })
            .await
            .unwrap();
            let calls = if c.tool_calls.is_empty() { extract_inline_tool_calls(&c.content, &names) } else { c.tool_calls };
            println!("[{provider}] prompt_tokens={:?} text={:?} calls={:?}", c.prompt_tokens, streamed, calls);
            assert!(!calls.is_empty(), "{provider}: aucun appel d'outil");
        }
    }
}
