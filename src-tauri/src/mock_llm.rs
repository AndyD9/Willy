//! Faux serveur compatible OpenAI pour les tests : chaque requête `/chat/completions` est
//! passée à un script qui décide de la réponse. Permet de tester la boucle d'agent
//! (compaction, anti-boucle, orchestrateur) sans modèle et sans réseau.
//! Une requête sur `/api/chat` reçoit la même réponse au format d'Ollama (NDJSON).

use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Default, Clone)]
pub struct Reply {
    pub content: String,
    /// Réflexion envoyée avant le texte (`reasoning_content`, comme llama.cpp).
    pub reasoning: String,
    /// (nom, arguments JSON)
    pub calls: Vec<(String, String)>,
    /// Code HTTP d'erreur à renvoyer à la place d'une réponse.
    pub status: Option<u16>,
    /// Ce que dit ce refus, et l'attente qu'il demande (`Retry-After`, en secondes).
    pub refusal: String,
    pub retry_after: Option<u64>,
    /// Erreur envoyée dans le flux SSE après le texte, comme llama.cpp quand il ne sait pas
    /// lire la sortie du modèle.
    pub stream_error: Option<String>,
    /// La réponse s'arrête sur la limite de tokens (`finish_reason` / `done_reason` « length »).
    pub truncated: bool,
}

impl Reply {
    pub fn text(t: &str) -> Self {
        Reply { content: t.into(), ..Default::default() }
    }
    pub fn call(name: &str, args: Value) -> Self {
        Reply { calls: vec![(name.into(), args.to_string())], ..Default::default() }
    }
    pub fn fail(status: u16) -> Self {
        Reply { status: Some(status), refusal: "panne simulée".into(), ..Default::default() }
    }
    pub fn refuse(status: u16, why: &str) -> Self {
        Reply { refusal: why.into(), ..Self::fail(status) }
    }
    pub fn stream_error(partial: &str, message: &str) -> Self {
        Reply { content: partial.into(), stream_error: Some(message.into()), ..Default::default() }
    }
}

pub struct MockLlm {
    pub url: String,
    pub requests: Arc<Mutex<Vec<Value>>>,
}

/// Un appel de résumé : le prompt système de compaction de Willy.
pub fn is_summary_request(req: &Value) -> bool {
    let system = req["messages"][0]["content"].as_str().unwrap_or("");
    system.starts_with("You compress the history") || system.starts_with("You maintain the running summary")
}

impl MockLlm {
    pub async fn start(script: impl Fn(&Value, usize) -> Reply + Send + Sync + 'static) -> MockLlm {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let requests: Arc<Mutex<Vec<Value>>> = Arc::default();
        let log = requests.clone();
        let script = Arc::new(script);
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let log = log.clone();
                let script = script.clone();
                tokio::spawn(async move {
                    let Some((path, body)) = read_request(&mut sock).await else { return };
                    // Le reste (/props, /models…) : ce faux serveur n'annonce rien sur lui-même.
                    if !path.ends_with("/chat/completions") && !path.ends_with("/api/chat") {
                        let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                        let _ = sock.shutdown().await;
                        return;
                    }
                    let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                    let n = {
                        let mut l = log.lock().unwrap();
                        l.push(req.clone());
                        l.len() - 1
                    };
                    let reply = script(&req, n);
                    let out = if path.ends_with("/api/chat") {
                        render_ollama(&body, &reply)
                    } else {
                        render(&req, &body, &reply)
                    };
                    let _ = sock.write_all(out.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        MockLlm { url, requests }
    }

    pub fn count(&self, f: impl Fn(&Value) -> bool) -> usize {
        self.requests.lock().unwrap().iter().filter(|r| f(r)).count()
    }
}

/// Chemin et corps de la requête.
async fn read_request(sock: &mut tokio::net::TcpStream) -> Option<(String, Vec<u8>)> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let header_end = loop {
        let n = sock.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_lowercase();
    let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
    let len: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0)))
        .unwrap_or(0);
    while buf.len() < header_end + len {
        let n = sock.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    Some((path, buf[header_end..].to_vec()))
}

fn render(req: &Value, body: &[u8], reply: &Reply) -> String {
    if let Some(status) = reply.status {
        let msg = json!({ "error": { "message": reply.refusal } }).to_string();
        let wait = reply.retry_after.map_or(String::new(), |s| format!("Retry-After: {s}\r\n"));
        return format!(
            "HTTP/1.1 {status} Error\r\n{wait}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{msg}",
            msg.len()
        );
    }
    // Tokens du prompt : ~3,5 caractères par token, comme un vrai tokenizer en moyenne.
    let prompt_tokens = (body.len() as f64 / 3.5) as u64;
    let mut sse = String::new();
    // llama.cpp avec `return_progress` : avancement de la lecture du prompt avant la réponse.
    if req["return_progress"] == json!(true) {
        sse += &format!(
            "data: {}\n\n",
            json!({"choices":[{"delta":{"role":"assistant","content":null}}],
                   "prompt_progress": {"total": prompt_tokens, "cache": 3, "processed": prompt_tokens, "time_ms": 5}})
        );
    }
    if !reply.reasoning.is_empty() {
        sse += &format!("data: {}\n\n", json!({"choices":[{"delta":{"reasoning_content": reply.reasoning}}]}));
    }
    if !reply.content.is_empty() {
        sse += &format!("data: {}\n\n", json!({"choices":[{"delta":{"content": reply.content}}]}));
    }
    for (i, (name, args)) in reply.calls.iter().enumerate() {
        let tc = json!({"index": i, "id": format!("call_{}", uuid::Uuid::new_v4().simple()), "type": "function",
                        "function": {"name": name, "arguments": args}});
        sse += &format!("data: {}\n\n", json!({"choices":[{"delta":{"tool_calls":[tc]}}]}));
    }
    if reply.truncated {
        sse += &format!("data: {}\n\n", json!({"choices":[{"delta":{}, "finish_reason": "length"}]}));
    }
    if let Some(message) = &reply.stream_error {
        sse += &format!("data: {}\n\n", json!({"error": {"code": 500, "message": message, "type": "server_error"}}));
        return format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{sse}");
    }
    sse += &format!(
        "data: {}\n\n",
        json!({"choices":[], "usage": {"prompt_tokens": prompt_tokens, "completion_tokens": 10},
               "timings": {"prompt_n": prompt_tokens.saturating_sub(3), "cache_n": 3, "prompt_ms": 12.5,
                           "predicted_n": 10, "predicted_ms": 100.0}})
    );
    sse += "data: [DONE]\n\n";
    format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{sse}")
}

fn http_error(status: u16) -> String {
    let msg = r#"{"error":"panne simulée"}"#;
    format!(
        "HTTP/1.1 {status} Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{msg}",
        msg.len()
    )
}

/// Format d'Ollama : une ligne JSON par morceau, texte et réflexion mot par mot, appels
/// d'outil entiers (arguments en objet), mesures sur la dernière ligne (`done`).
fn render_ollama(body: &[u8], reply: &Reply) -> String {
    if let Some(status) = reply.status {
        return http_error(status);
    }
    let prompt_tokens = (body.len() as f64 / 3.5) as u64;
    let line = |message: Value| format!("{}\n", json!({"model": "m", "message": message, "done": false}));
    let mut out = String::new();
    for w in reply.reasoning.split_inclusive(' ') {
        out += &line(json!({"role": "assistant", "content": "", "thinking": w}));
    }
    for w in reply.content.split_inclusive(' ') {
        out += &line(json!({"role": "assistant", "content": w}));
    }
    if !reply.calls.is_empty() {
        let calls: Vec<Value> = reply
            .calls
            .iter()
            .map(|(name, args)| {
                let args: Value = serde_json::from_str(args).unwrap_or(Value::Null);
                json!({"function": {"name": name, "arguments": args}})
            })
            .collect();
        out += &line(json!({"role": "assistant", "content": "", "tool_calls": calls}));
    }
    if let Some(message) = &reply.stream_error {
        out += &format!("{}\n", json!({"error": message}));
    } else {
        out += &format!(
            "{}\n",
            json!({"model": "m", "message": {"role": "assistant", "content": ""}, "done": true,
                   "done_reason": if reply.truncated { "length" } else { "stop" },
                   "prompt_eval_count": prompt_tokens, "prompt_eval_duration": 12_500_000,
                   "eval_count": 10, "eval_duration": 100_000_000})
        );
    }
    format!("HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nConnection: close\r\n\r\n{out}")
}
