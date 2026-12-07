//! Client LLM en streaming : API native Ollama, ou API compatible OpenAI
//! (llama.cpp server, LM Studio, vLLM, Jan…).

use crate::loopguard::LoopGuard;
use crate::types::{Endpoint, Message, Server, Stats, ToolCall};
use anyhow::{bail, Result};
use futures_util::StreamExt;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};
use tokio_util::sync::CancellationToken;

pub enum Delta {
    Text(String),
    Reasoning(String),
    /// llama.cpp : avancement de la lecture du prompt (tokens lus, total, repris du cache).
    Progress { processed: u64, total: u64, cache: u64 },
}

/// Adresses reconnues comme des serveurs llama.cpp (par `server_info`) : eux seuls reçoivent
/// `return_progress`, qu'un serveur strict pourrait refuser.
static LLAMA_CPP: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

fn is_llama_cpp(base_url: &str) -> bool {
    LLAMA_CPP.lock().unwrap().contains(&base(base_url))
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

/// Un détecteur par flux : texte, réflexion, arguments de chaque appel d'outil.
struct Guards {
    text: LoopGuard,
    reasoning: LoopGuard,
    args: Vec<LoopGuard>,
}

impl Guards {
    fn new() -> Self {
        Guards { text: LoopGuard::for_text(), reasoning: LoopGuard::for_text(), args: Vec::new() }
    }

    fn args(&mut self, idx: usize, chunk: &str) -> bool {
        while self.args.len() <= idx {
            self.args.push(LoopGuard::for_code());
        }
        self.args[idx].push(chunk)
    }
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

async fn get_json(req: reqwest::RequestBuilder) -> Result<Value> {
    let resp = req.send().await.map_err(|e| {
        if e.is_connect() {
            anyhow::anyhow!("aucun serveur ne répond à cette adresse")
        } else {
            e.into()
        }
    })?;
    Ok(check_status(resp).await?.json().await?)
}

pub async fn list_models(http: &reqwest::Client, s: &Server) -> Result<Vec<String>> {
    let base = base(&s.base_url);
    let mut names: Vec<String> = if s.provider == "ollama" {
        let v = get_json(http.get(format!("{base}/api/tags"))).await?;
        v["models"]
            .as_array()
            .map(|a| a.iter().filter_map(|m| m["name"].as_str().map(String::from)).collect())
            .unwrap_or_default()
    } else {
        let v = get_json(with_auth(http.get(format!("{base}/models")), &s.api_key)).await?;
        v["data"]
            .as_array()
            .map(|a| a.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect())
            .unwrap_or_default()
    };
    names.sort();
    Ok(names)
}

/// Ce que le serveur sait de lui-même (llama.cpp expose /props).
#[derive(serde::Serialize, Default)]
pub struct ServerInfo {
    /// Contexte disponible par requête (par « slot » chez llama.cpp).
    pub context_window: Option<u64>,
    /// Nombre de requêtes que le serveur traite en parallèle (--parallel).
    pub slots: Option<u64>,
    pub kind: Option<String>,
}

pub async fn server_info(http: &reqwest::Client, s: &Server) -> Result<ServerInfo> {
    if s.provider == "ollama" {
        return Ok(ServerInfo { kind: Some("ollama".into()), ..Default::default() });
    }
    let b = base(&s.base_url);
    let root = b.strip_suffix("/v1").unwrap_or(&b);
    match get_json(with_auth(http.get(format!("{root}/props")), &s.api_key)).await {
        Ok(v) => {
            LLAMA_CPP.lock().unwrap().insert(b.clone());
            Ok(ServerInfo {
            context_window: v["default_generation_settings"]["n_ctx"].as_u64(),
            slots: v["total_slots"].as_u64(),
            kind: Some("llama.cpp".into()),
            })
        }
        // Pas un serveur llama.cpp (LM Studio, vLLM…) : rien à détecter.
        Err(_) => Ok(ServerInfo::default()),
    }
}

/// Lit une réponse ligne par ligne, en s'arrêtant si la session est interrompue.
/// `f` renvoie `false` pour arrêter la lecture.
async fn for_each_line<F>(resp: reqwest::Response, cancel: &CancellationToken, mut f: F) -> Result<()>
where
    F: FnMut(&str) -> Result<bool>,
{
    let mut stream = resp.bytes_stream();
    let mut buf: Vec<u8> = Vec::new();
    loop {
        let chunk = tokio::select! {
            _ = cancel.cancelled() => bail!("interrompu"),
            c = stream.next() => c,
        };
        let Some(chunk) = chunk else { break };
        buf.extend_from_slice(&chunk?);
        while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim();
            if !line.is_empty() && !f(line)? {
                return Ok(());
            }
        }
    }
    let rest = String::from_utf8_lossy(&buf);
    if !rest.trim().is_empty() {
        f(rest.trim())?;
    }
    Ok(())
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

/// llama.cpp n'a pas su lire la sortie du modèle (appel d'outil mal formé) : l'erreur est
/// due au tirage, une nouvelle génération passe en général.
pub fn is_parse_failure(e: &anyhow::Error) -> bool {
    let s = format!("{e:#}");
    s.contains("does not match the expected") || s.contains("Failed to parse")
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
        complete_ollama(http, ep, messages, tools, cancel, on_delta).await
    } else {
        complete_openai(http, ep, messages, tools, cancel, on_delta).await
    }
}

async fn complete_openai(
    http: &reqwest::Client,
    ep: &Endpoint,
    messages: &[Message],
    tools: &[Value],
    cancel: &CancellationToken,
    mut on_delta: impl FnMut(Delta),
) -> Result<Completion> {
    let msgs: Vec<Value> = messages
        .iter()
        .map(|m| {
            let mut o = json!({ "role": m.role, "content": m.wire_content() });
            if !m.tool_calls.is_empty() {
                o["tool_calls"] = m
                    .tool_calls
                    .iter()
                    .map(|t| json!({"id": t.id, "type": "function", "function": {"name": t.name, "arguments": t.arguments}}))
                    .collect();
            }
            if let Some(id) = &m.tool_call_id {
                o["tool_call_id"] = json!(id);
            }
            o
        })
        .collect();
    let mut body = json!({
        "model": ep.model,
        "messages": msgs,
        "stream": true,
        "stream_options": { "include_usage": true },
        // Sans ce drapeau, llama.cpp n'autorise qu'un appel d'outil par réponse.
        "parallel_tool_calls": true,
    });
    if !tools.is_empty() {
        body["tools"] = json!(tools);
    }
    if let Some(t) = ep.temperature {
        body["temperature"] = json!(t);
    }
    if let Some(m) = ep.max_tokens {
        body["max_tokens"] = json!(m);
    }
    if let Some(on) = ep.thinking {
        // llama.cpp (--jinja) et vLLM transmettent ces options au modèle de chat (Qwen, etc.).
        body["chat_template_kwargs"] = json!({ "enable_thinking": on });
    }
    if let Some(slot) = ep.slot {
        body["id_slot"] = json!(slot);
    }
    if is_llama_cpp(&ep.base_url) {
        body["return_progress"] = json!(true);
    }

    let resp = with_auth(http.post(format!("{}/chat/completions", base(&ep.base_url))), &ep.api_key)
        .json(&body)
        .send()
        .await?;
    let resp = check_status(resp).await?;

    let mut content = String::new();
    let mut partial: Vec<(String, String, String)> = Vec::new(); // (id, nom, arguments)
    let mut prompt_tokens = None;
    let mut stats = Stats::default();
    let mut guards = Guards::new();
    let mut looped = None;
    let mut truncated = false;

    for_each_line(resp, cancel, |line| {
        let Some(data) = line.strip_prefix("data:") else { return Ok(true) };
        let data = data.trim();
        if data == "[DONE]" {
            return Ok(false);
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else { return Ok(true) };
        if let Some(err) = v.get("error") {
            bail!("erreur du modèle : {err}");
        }
        if let Some(u) = v["usage"]["prompt_tokens"].as_u64() {
            prompt_tokens = Some(u);
            stats.prompt_tokens = Some(u);
        }
        if let Some(u) = v["usage"]["completion_tokens"].as_u64() {
            stats.gen_tokens = Some(u);
        }
        if let Some(u) = v["usage"]["prompt_tokens_details"]["cached_tokens"].as_u64() {
            stats.cached_tokens = Some(u);
        }
        let pp = &v["prompt_progress"];
        if let (Some(processed), Some(total)) = (pp["processed"].as_u64(), pp["total"].as_u64()) {
            on_delta(Delta::Progress { processed, total, cache: pp["cache"].as_u64().unwrap_or(0) });
        }
        // llama.cpp : temps de traitement et part reprise du cache.
        let t = &v["timings"];
        if t.is_object() {
            stats.prompt_ms = t["prompt_ms"].as_f64();
            stats.gen_ms = t["predicted_ms"].as_f64();
            if let Some(n) = t["predicted_n"].as_u64() {
                stats.gen_tokens = Some(n);
            }
            if let Some(c) = t["cache_n"].as_u64() {
                stats.cached_tokens = Some(c);
            }
            if let (Some(p), Some(c)) = (t["prompt_n"].as_u64(), t["cache_n"].as_u64()) {
                stats.prompt_tokens.get_or_insert(p + c);
            }
        }
        if v["choices"][0]["finish_reason"].as_str() == Some("length") {
            truncated = true;
        }
        let delta = &v["choices"][0]["delta"];
        if let Some(t) = delta["content"].as_str()
            && !t.is_empty() {
                content.push_str(t);
                on_delta(Delta::Text(t.to_string()));
                if guards.text.push(t) {
                    looped = Some(Looped::Text);
                }
            }
        for key in ["reasoning_content", "reasoning"] {
            if let Some(t) = delta[key].as_str()
                && !t.is_empty() {
                    on_delta(Delta::Reasoning(t.to_string()));
                    if guards.reasoning.push(t) {
                        looped = Some(Looped::Reasoning);
                    }
                }
        }
        if let Some(tcs) = delta["tool_calls"].as_array() {
            for tc in tcs {
                let idx = tc["index"].as_u64().unwrap_or(0) as usize;
                while partial.len() <= idx {
                    partial.push(Default::default());
                }
                let p = &mut partial[idx];
                if let Some(id) = tc["id"].as_str() {
                    p.0 = id.to_string();
                }
                if let Some(n) = tc["function"]["name"].as_str() {
                    p.1.push_str(n);
                }
                match &tc["function"]["arguments"] {
                    Value::String(a) => {
                        p.2.push_str(a);
                        if guards.args(idx, a) {
                            looped = Some(Looped::ToolArgs(p.1.clone()));
                        }
                    }
                    Value::Object(_) => p.2 = tc["function"]["arguments"].to_string(),
                    _ => {}
                }
            }
        }
        // Boucle : on ferme la connexion, ce qui arrête aussi la génération côté serveur.
        Ok(looped.is_none())
    })
    .await?;

    if looped.is_some() {
        content = guards.text.kept().to_string();
        partial.clear();
    }
    let tool_calls = partial
        .into_iter()
        .filter(|(_, name, _)| !name.is_empty())
        .map(|(id, name, args)| ToolCall {
            id: if id.is_empty() { new_call_id() } else { id },
            name,
            arguments: if args.trim().is_empty() { "{}".into() } else { args },
        })
        .collect();
    Ok(Completion { content, tool_calls, prompt_tokens, stats, looped, truncated })
}

async fn complete_ollama(
    http: &reqwest::Client,
    ep: &Endpoint,
    messages: &[Message],
    tools: &[Value],
    cancel: &CancellationToken,
    mut on_delta: impl FnMut(Delta),
) -> Result<Completion> {
    let msgs: Vec<Value> = messages
        .iter()
        .map(|m| {
            let mut o = json!({ "role": m.role, "content": m.wire_content() });
            if !m.tool_calls.is_empty() {
                o["tool_calls"] = m
                    .tool_calls
                    .iter()
                    .map(|t| {
                        let args: Value = serde_json::from_str(&t.arguments).unwrap_or(json!({}));
                        json!({"function": {"name": t.name, "arguments": args}})
                    })
                    .collect();
            }
            if m.role == "tool"
                && let Some(n) = &m.name {
                    o["tool_name"] = json!(n);
                }
            o
        })
        .collect();
    let mut body = json!({
        "model": ep.model,
        "messages": msgs,
        "stream": true,
        "options": { "num_ctx": ep.context_window },
    });
    if !tools.is_empty() {
        body["tools"] = json!(tools);
    }
    if let Some(t) = ep.temperature {
        body["options"]["temperature"] = json!(t);
    }
    if let Some(m) = ep.max_tokens {
        body["options"]["num_predict"] = json!(m);
    }
    if let Some(on) = ep.thinking {
        body["think"] = json!(on);
    }

    let url = format!("{}/api/chat", base(&ep.base_url));
    let mut resp = http.post(&url).json(&body).send().await?;
    // Un modèle sans mode de réflexion refuse le paramètre `think` : on réessaie sans.
    if resp.status() == reqwest::StatusCode::BAD_REQUEST && body.get("think").is_some() {
        body.as_object_mut().unwrap().remove("think");
        resp = http.post(&url).json(&body).send().await?;
    }
    let resp = check_status(resp).await?;

    let mut content = String::new();
    let mut tool_calls = Vec::new();
    let mut prompt_tokens = None;
    let mut stats = Stats::default();
    let mut guards = Guards::new();
    let mut looped = None;
    let mut truncated = false;

    for_each_line(resp, cancel, |line| {
        let Ok(v) = serde_json::from_str::<Value>(line) else { return Ok(true) };
        if let Some(e) = v["error"].as_str() {
            bail!("erreur d'Ollama : {e}");
        }
        let msg = &v["message"];
        if let Some(t) = msg["content"].as_str()
            && !t.is_empty() {
                content.push_str(t);
                on_delta(Delta::Text(t.to_string()));
                if guards.text.push(t) {
                    looped = Some(Looped::Text);
                    return Ok(false);
                }
            }
        if let Some(t) = msg["thinking"].as_str()
            && !t.is_empty() {
                on_delta(Delta::Reasoning(t.to_string()));
                if guards.reasoning.push(t) {
                    looped = Some(Looped::Reasoning);
                    return Ok(false);
                }
            }
        if let Some(tcs) = msg["tool_calls"].as_array() {
            for tc in tcs {
                let f = &tc["function"];
                let Some(name) = f["name"].as_str() else { continue };
                let arguments = match &f["arguments"] {
                    Value::String(a) => a.clone(),
                    Value::Null => "{}".into(),
                    other => other.to_string(),
                };
                let id = tc["id"].as_str().map(String::from).unwrap_or_else(new_call_id);
                tool_calls.push(ToolCall { id, name: name.to_string(), arguments });
            }
        }
        if v["done"].as_bool() == Some(true) {
            prompt_tokens = v["prompt_eval_count"].as_u64();
            stats.prompt_tokens = prompt_tokens;
            stats.gen_tokens = v["eval_count"].as_u64();
            stats.prompt_ms = v["prompt_eval_duration"].as_f64().map(|ns| ns / 1e6);
            stats.gen_ms = v["eval_duration"].as_f64().map(|ns| ns / 1e6);
            truncated = v["done_reason"].as_str() == Some("length");
            return Ok(false);
        }
        Ok(true)
    })
    .await?;

    if looped.is_some() {
        content = guards.text.kept().to_string();
        tool_calls.clear();
    }
    Ok(Completion { content, tool_calls, prompt_tokens, stats, looped, truncated })
}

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
        let ep = s.endpoint("main");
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

    #[tokio::test]
    #[ignore]
    async fn detects_llama_cpp_server() {
        let s = crate::types::test_settings().servers[0].clone();
        let info = server_info(&reqwest::Client::new(), &s).await.unwrap();
        println!("[{}] kind={:?} context_window={:?} slots={:?}", s.provider, info.kind, info.context_window, info.slots);
        if s.provider == "openai" {
            assert!(info.context_window.is_some() && info.slots.is_some());
        }
    }

    #[tokio::test]
    async fn asks_llama_cpp_for_prompt_progress() {
        let mock = crate::mock_llm::MockLlm::start(|_, _| crate::mock_llm::Reply::text("ok")).await;
        let ep = crate::types::Settings::single("openai", &mock.url, "m", 8192).endpoint("main");
        let run = |ep: Endpoint| async move {
            let mut seen = Vec::new();
            complete(&reqwest::Client::new(), &ep, &[Message::user("hi".into())], &[], &CancellationToken::new(), |d| {
                if let Delta::Progress { processed, total, cache } = d {
                    seen.push((processed, total, cache));
                }
            })
            .await
            .unwrap();
            seen
        };
        // Serveur inconnu : on ne demande rien de spécial.
        assert!(run(ep.clone()).await.is_empty());
        assert!(mock.requests.lock().unwrap()[0].get("return_progress").is_none());
        // Reconnu comme llama.cpp : progression demandée et relayée.
        LLAMA_CPP.lock().unwrap().insert(base(&mock.url));
        let seen = run(ep).await;
        assert_eq!(mock.requests.lock().unwrap()[1]["return_progress"], json!(true));
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].2, 3);
        assert_eq!(seen[0].0, seen[0].1);
    }

    #[tokio::test]
    async fn sends_role_options_and_reads_timings() {
        let mock = crate::mock_llm::MockLlm::start(|_, _| crate::mock_llm::Reply::text("ok")).await;
        let mut ep = crate::types::Settings::single("openai", &mock.url, "m", 8192).endpoint("summary");
        ep.slot = Some(1);
        let c = complete(&reqwest::Client::new(), &ep, &[Message::user("hi".into())], &[], &CancellationToken::new(), |_| {})
            .await
            .unwrap();
        let req = mock.requests.lock().unwrap()[0].clone();
        assert_eq!(req["chat_template_kwargs"]["enable_thinking"], json!(false));
        assert_eq!(req["id_slot"], json!(1));
        assert!(req["temperature"].as_f64().unwrap() < 0.3);
        assert_eq!(req["max_tokens"], json!(2000));
        assert_eq!(c.stats.cached_tokens, Some(3));
        assert!(c.stats.gen_ms.is_some() && c.stats.prompt_ms.is_some());
    }

    // --- Ollama (NDJSON), contre le faux serveur en mode `/api/chat` ---

    const LOOPING: &str = "Le réseau d'échange permet aux opérateurs de s'interconnecter localement, \
        ce qui réduit la latence et les coûts de transit pour tout le monde. ";

    #[derive(Default)]
    struct Streamed {
        text: String,
        reasoning: String,
    }

    async fn ollama(mock: &crate::mock_llm::MockLlm, role: &str, msgs: &[Message]) -> (Result<Completion>, Streamed) {
        let ep = crate::types::Settings::single("ollama", &mock.url, "m", 8192).endpoint(role);
        let mut seen = Streamed::default();
        let c = complete(&reqwest::Client::new(), &ep, msgs, &[], &CancellationToken::new(), |d| match d {
            Delta::Text(t) => seen.text.push_str(&t),
            Delta::Reasoning(t) => seen.reasoning.push_str(&t),
            Delta::Progress { .. } => {}
        })
        .await;
        (c, seen)
    }

    #[tokio::test]
    async fn ollama_streams_text_reasoning_calls_and_stats() {
        use crate::mock_llm::{MockLlm, Reply};
        let mock = MockLlm::start(|_, _| Reply {
            reasoning: "Je regarde le fichier. ".into(),
            content: "Je lis a.txt tout de suite.".into(),
            calls: vec![("read_file".into(), json!({"path": "a.txt"}).to_string())],
            ..Default::default()
        })
        .await;
        let (c, seen) = ollama(&mock, "main", &[Message::user("hi".into())]).await;
        let c = c.unwrap();
        assert_eq!(c.content, "Je lis a.txt tout de suite.");
        assert_eq!(seen.text, c.content);
        assert_eq!(seen.reasoning, "Je regarde le fichier. ");
        assert_eq!(c.tool_calls.len(), 1);
        assert_eq!(c.tool_calls[0].name, "read_file");
        assert!(c.tool_calls[0].id.starts_with("call_"));
        assert_eq!(serde_json::from_str::<Value>(&c.tool_calls[0].arguments).unwrap(), json!({"path": "a.txt"}));
        assert!(c.looped.is_none() && !c.truncated);
        assert!(c.prompt_tokens.is_some());
        assert_eq!(c.stats.prompt_tokens, c.prompt_tokens);
        assert_eq!(c.stats.gen_tokens, Some(10));
        assert_eq!(c.stats.prompt_ms, Some(12.5));
        assert_eq!(c.stats.gen_ms, Some(100.0));
        let req = mock.requests.lock().unwrap()[0].clone();
        assert_eq!(req["stream"], json!(true));
        assert_eq!(req["options"]["num_ctx"], json!(8192));
        assert!(req.get("stream_options").is_none());
    }

    #[tokio::test]
    async fn ollama_request_carries_history_and_retries_without_think() {
        use crate::mock_llm::{MockLlm, Reply};
        // Modèle sans mode de réflexion : `think` refusé (400), on réessaie sans.
        let mock = MockLlm::start(|req, _| if req.get("think").is_some() { Reply::fail(400) } else { Reply::text("ok") }).await;
        let call = ToolCall { id: "call_1".into(), name: "read_file".into(), arguments: r#"{"path":"a.txt"}"#.into() };
        let msgs = [
            Message::user("lis a.txt".into()),
            Message { role: "assistant".into(), tool_calls: vec![call], ..Default::default() },
            Message::tool_result("call_1", "read_file", "contenu".into(), false),
        ];
        let (c, _) = ollama(&mock, "summary", &msgs).await;
        assert_eq!(c.unwrap().content, "ok");
        let reqs = mock.requests.lock().unwrap().clone();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0]["think"], json!(false));
        assert!(reqs[1].get("think").is_none());
        let req = &reqs[1];
        assert_eq!(req["options"]["num_predict"], json!(2000));
        assert!(req["options"]["temperature"].as_f64().unwrap() < 0.3);
        assert_eq!(req["messages"][1]["tool_calls"][0]["function"]["arguments"], json!({"path": "a.txt"}));
        assert_eq!(req["messages"][2]["tool_name"], json!("read_file"));
    }

    #[tokio::test]
    async fn ollama_looping_text_is_cut_and_the_stream_stops() {
        use crate::mock_llm::{MockLlm, Reply};
        let full = format!("Voici l'article.\n\n{}", LOOPING.repeat(30));
        let reply = Reply { content: full.clone(), calls: vec![("write_file".into(), "{}".into())], ..Default::default() };
        let mock = MockLlm::start(move |_, _| reply.clone()).await;
        let (c, seen) = ollama(&mock, "main", &[Message::user("hi".into())]).await;
        let c = c.unwrap();
        assert_eq!(c.looped, Some(Looped::Text));
        assert_eq!(c.content.matches("réduit la latence").count(), 1, "{}", c.content);
        assert!(c.tool_calls.is_empty());
        // Lecture arrêtée à la boucle : ni la fin du texte, ni la ligne finale (mesures).
        assert!(seen.text.len() < full.len());
        assert_eq!(c.stats.gen_tokens, None);
    }

    #[tokio::test]
    async fn ollama_looping_reasoning_is_reported() {
        use crate::mock_llm::{MockLlm, Reply};
        let mock = MockLlm::start(|_, _| Reply { reasoning: LOOPING.repeat(30), content: "ok".into(), ..Default::default() }).await;
        let (c, seen) = ollama(&mock, "main", &[Message::user("hi".into())]).await;
        let c = c.unwrap();
        assert_eq!(c.looped, Some(Looped::Reasoning));
        assert!(c.content.is_empty() && seen.text.is_empty());
    }

    #[tokio::test]
    async fn ollama_reports_stream_errors_and_truncation() {
        use crate::mock_llm::{MockLlm, Reply};
        let mock = MockLlm::start(|_, n| {
            if n == 0 { Reply::stream_error("début", "plantage") } else { Reply { truncated: true, ..Reply::text("coupé") } }
        })
        .await;
        let (c, _) = ollama(&mock, "main", &[Message::user("hi".into())]).await;
        let e = format!("{:#}", c.err().unwrap());
        assert!(e.contains("erreur d'Ollama") && e.contains("plantage"), "{e}");
        let (c, _) = ollama(&mock, "main", &[Message::user("hi".into())]).await;
        assert!(c.unwrap().truncated);
    }

    #[tokio::test]
    async fn openai_reports_truncation_and_stream_errors() {
        use crate::mock_llm::{MockLlm, Reply};
        let mock = MockLlm::start(|_, n| {
            if n == 0 { Reply { truncated: true, ..Reply::text("coupé") } } else { Reply::stream_error("début", "plantage") }
        })
        .await;
        let ep = crate::types::Settings::single("openai", &mock.url, "m", 8192).endpoint("main");
        let (http, msgs, cancel) = (reqwest::Client::new(), [Message::user("hi".into())], CancellationToken::new());
        let c = complete(&http, &ep, &msgs, &[], &cancel, |_| {}).await.unwrap();
        assert!(c.truncated && c.looped.is_none());
        assert_eq!(c.content, "coupé");
        let e = format!("{:#}", complete(&http, &ep, &msgs, &[], &cancel, |_| {}).await.err().unwrap());
        assert!(e.contains("erreur du modèle") && e.contains("plantage"), "{e}");
    }
}
