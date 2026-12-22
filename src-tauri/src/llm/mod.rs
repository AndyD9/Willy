//! Client LLM en streaming : API native Ollama, ou API compatible OpenAI
//! (llama.cpp server, LM Studio, vLLM, Jan…).
//!
//! Chaque client (`openai`, `ollama`) ne connaît que son format : requête, décodage des
//! lignes du flux. Garde-fous de boucle, coupe et assemblage de la réponse sont communs
//! (`stream`).

mod catalog;
mod extras;
mod inline;
mod ollama;
mod openai;
mod server;
mod stream;

pub use inline::extract_inline_tool_calls;
pub use server::{ServerInfo, list_models, server_info, sync_servers};

use crate::tools;
use crate::types::{Endpoint, Message, Server, Stats, ToolCall};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub enum Delta {
    Text(String),
    Reasoning(String),
    /// llama.cpp : avancement de la lecture du prompt (tokens lus, total, repris du cache).
    Progress {
        processed: u64,
        total: u64,
        cache: u64,
    },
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
    let answer = async {
        if ep.provider == "ollama" {
            ollama::complete(http, ep, messages, tools, on_delta).await
        } else {
            openai::complete(http, ep, messages, tools, on_delta).await
        }
    };
    // Un arrêt ferme la connexion où qu'on en soit, même si le serveur n'a encore rien répondu.
    tokio::select! {
        biased;
        _ = cancel.cancelled() => bail!("interrompu"),
        done = answer => done,
    }
}

/// llama.cpp n'a pas su lire la sortie du modèle (appel d'outil mal formé) : l'erreur est
/// due au tirage, une nouvelle génération passe en général.
pub fn is_parse_failure(e: &anyhow::Error) -> bool {
    let s = format!("{e:#}");
    s.contains("does not match the expected") || s.contains("Failed to parse")
}

/// Note du message qui porte les images d'outils : seul un message de l'utilisateur peut en
/// contenir dans l'API d'OpenAI comme dans celle d'Ollama.
const PICTURES_NOTE: &str = "[Willy] Images returned by the tool calls above, in order:";

/// Le contenu d'un message de l'utilisateur et de ses images, au format d'OpenAI.
fn picture_parts(text: &str, pictures: &[&crate::images::Encoded]) -> Value {
    let mut content = vec![serde_json::json!({ "type": "text", "text": text })];
    content.extend(pictures.iter().map(|p| serde_json::json!({ "type": "image_url", "image_url": { "url": p.data_url() } })));
    Value::Array(content)
}

/// Les messages au format du serveur. Après chaque suite de résultats d'outils qui ont des images
/// à montrer au modèle, `pictures` fabrique le message qui les porte.
fn wire_messages(
    messages: &[Message],
    message: impl Fn(&Message) -> Value,
    pictures: impl Fn(&str, &[&crate::images::Encoded]) -> Value,
) -> Vec<Value> {
    let mut out = Vec::with_capacity(messages.len());
    let mut pending: Vec<&crate::images::Encoded> = Vec::new();
    for m in messages {
        if m.role != "tool" && !pending.is_empty() {
            out.push(pictures(PICTURES_NOTE, &std::mem::take(&mut pending)));
        }
        out.push(message(m));
        // Les images jointes par l'utilisateur sont dans son message : chaque client les y met.
        if m.role == "tool" {
            pending.extend(&m.pictures);
        }
    }
    if !pending.is_empty() {
        out.push(pictures(PICTURES_NOTE, &pending));
    }
    out
}

fn new_call_id() -> String {
    format!("call_{}", &uuid::Uuid::new_v4().simple().to_string()[..12])
}

fn base(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

pub(crate) fn with_auth(req: reqwest::RequestBuilder, key: &str) -> reqwest::RequestBuilder {
    if key.trim().is_empty() { req } else { req.bearer_auth(key.trim()) }
}

/// Le serveur a refusé la requête.
#[derive(Debug)]
struct Refused {
    status: u16,
    /// Sa réponse, telle quelle.
    body: String,
    /// Attente qu'il demande avant de réessayer.
    retry_after: Option<Duration>,
}

impl std::error::Error for Refused {}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let told =
            serde_json::from_str::<Value>(&self.body).map_or_else(|_| self.body.clone(), |v| error_text(v.get("error").unwrap_or(&v)));
        let told = tools::clip(told.trim(), 600);
        let status = self.status;
        match status {
            401 => write!(f, "clé d'API refusée ou manquante (401) : renseigne-la dans Réglages → Modèles"),
            402 => write!(
                f,
                "crédit épuisé ou clé d'API manquante (402) : recharge ton compte chez le fournisseur, ou renseigne la clé dans Réglages → Modèles. {told}"
            ),
            403 => write!(f, "accès refusé à ce compte ou à cette clé (403). {told}"),
            429 => write!(f, "trop de demandes pour l'instant (429) : réessaie dans un moment. {told}"),
            _ => write!(f, "le serveur du modèle a répondu {status} : {told}"),
        }
    }
}

/// Ce que dit une erreur au format d'OpenAI (`message`), ou dans celui du serveur.
fn error_text(error: &Value) -> String {
    let said = error.as_str().or_else(|| error["message"].as_str());
    said.map_or_else(|| error.to_string(), String::from)
}

/// La réponse d'un serveur de modèles ; un serveur éteint ou un refus se dit en clair.
pub(crate) async fn fetch(req: reqwest::RequestBuilder) -> Result<reqwest::Response> {
    let resp = req.send().await.map_err(|e| if e.is_connect() { anyhow!("aucun serveur ne répond à cette adresse") } else { e.into() })?;
    if resp.status().is_success() {
        return Ok(resp);
    }
    let status = resp.status().as_u16();
    let asked = resp.headers().get(reqwest::header::RETRY_AFTER).and_then(|v| v.to_str().ok()?.trim().parse().ok());
    let retry_after = asked.map(Duration::from_secs);
    Err(Refused { status, body: resp.text().await.unwrap_or_default(), retry_after }.into())
}

/// Nouveaux essais quand un serveur occupé demande d'attendre, et attente la plus longue.
const RETRIES: usize = 2;
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// Envoie une requête. Un fournisseur en ligne occupé (429, 503) dit combien attendre : on attend et on
/// réessaie, sauf si c'est trop long.
async fn send(request: impl Fn() -> reqwest::RequestBuilder) -> Result<reqwest::Response> {
    let mut left = RETRIES;
    loop {
        let refused = match fetch(request()).await {
            Ok(resp) => return Ok(resp),
            Err(e) => e,
        };
        let busy = refused.downcast_ref::<Refused>().filter(|r| matches!(r.status, 429 | 503)).and_then(|r| r.retry_after);
        let Some(wait) = busy.filter(|w| left > 0 && *w <= LONGEST_WAIT) else { return Err(refused) };
        left -= 1;
        tokio::time::sleep(wait).await;
    }
}

/// Ce modèle sait-il appeler un outil ? Une vraie question, courte, pour un serveur qui ne le dit pas.
pub async fn try_tools(http: &reqwest::Client, server: &Server, model: &str) -> Result<bool> {
    let ep = Endpoint {
        provider: server.provider.clone(),
        base_url: server.base_url.clone(),
        api_key: server.api_key.clone(),
        model: model.into(),
        context_window: server.context_window,
        // De quoi laisser un modèle réfléchir avant d'appeler.
        max_tokens: Some(2048),
        ..Default::default()
    };
    let tool = json!({ "type": "function", "function": {
        "name": "read_file",
        "description": "Read a text file of the project.",
        "parameters": { "type": "object", "properties": { "path": { "type": "string" } }, "required": ["path"] },
    } });
    let ask = [Message::user("Read the file notes.txt with the read_file tool.".into())];
    match complete(http, &ep, &ask, &[tool], &CancellationToken::new(), |_| {}).await {
        Ok(c) => Ok(!c.tool_calls.is_empty() || !extract_inline_tool_calls(&c.content, &["read_file".into()]).is_empty()),
        // Un serveur qui n'en veut pas pour ce modèle refuse la requête en le disant.
        Err(e) => match e.downcast_ref::<Refused>() {
            Some(r) if matches!(r.status, 400 | 404 | 422) && ["tool", "function"].iter().any(|w| r.body.to_lowercase().contains(w)) => {
                Ok(false)
            }
            _ => Err(e),
        },
    }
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
                if let Delta::Text(t) = d {
                    streamed.push_str(&t)
                }
            })
            .await
            .unwrap();
            let calls = if c.tool_calls.is_empty() { extract_inline_tool_calls(&c.content, &names) } else { c.tool_calls };
            println!("[{provider}] prompt_tokens={:?} text={:?} calls={:?}", c.prompt_tokens, streamed, calls);
            assert!(!calls.is_empty(), "{provider}: aucun appel d'outil");
        }
    }
}
