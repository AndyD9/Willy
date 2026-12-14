//! API native d'Ollama (`/api/chat`) : une ligne JSON par morceau, appels d'outil entiers,
//! mesures sur la dernière ligne (`done`).

use super::stream::{collect, Accumulator};
use super::{base, check_status, new_call_id, wire_messages, Completion, Delta};
use crate::types::{Endpoint, Message, ToolCall};
use anyhow::{bail, Result};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

pub(super) async fn complete(
    http: &reqwest::Client,
    ep: &Endpoint,
    messages: &[Message],
    tools: &[Value],
    cancel: &CancellationToken,
    on_delta: impl FnMut(Delta),
) -> Result<Completion> {
    let mut body = request(ep, messages, tools);
    let url = format!("{}/api/chat", base(&ep.base_url));
    let mut resp = http.post(&url).json(&body).send().await?;
    // Un modèle sans mode de réflexion refuse le paramètre `think` : on réessaie sans.
    if resp.status() == reqwest::StatusCode::BAD_REQUEST && body.get("think").is_some() {
        body.as_object_mut().unwrap().remove("think");
        resp = http.post(&url).json(&body).send().await?;
    }
    let resp = check_status(resp).await?;
    collect(resp, cancel, on_delta, read_line).await
}

fn request(ep: &Endpoint, messages: &[Message], tools: &[Value]) -> Value {
    let msgs = wire_messages(
        messages,
        |m| {
            let mut o = json!({ "role": m.role, "content": m.wire_content() });
            if m.role == "user" && !m.pictures.is_empty() {
                o["images"] = m.pictures.iter().map(|p| json!(p.data)).collect();
            }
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
                && let Some(n) = &m.name
            {
                o["tool_name"] = json!(n);
            }
            o
        },
        |note, pictures| {
            let images: Vec<&str> = pictures.iter().map(|p| p.data.as_str()).collect();
            json!({ "role": "user", "content": note, "images": images })
        },
    );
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
    body
}

/// Une ligne du flux NDJSON. Renvoie `false` pour fermer le flux.
fn read_line(acc: &mut Accumulator<impl FnMut(Delta)>, line: &str) -> Result<bool> {
    let Ok(v) = serde_json::from_str::<Value>(line) else { return Ok(true) };
    if let Some(e) = v["error"].as_str() {
        bail!("erreur d'Ollama : {e}");
    }
    let msg = &v["message"];
    // Boucle : on ferme la connexion tout de suite, sans lire la suite de la ligne.
    if let Some(t) = msg["content"].as_str() {
        acc.text(t);
        if acc.looped() {
            return Ok(false);
        }
    }
    if let Some(t) = msg["thinking"].as_str() {
        acc.reasoning(t);
        if acc.looped() {
            return Ok(false);
        }
    }
    for tc in msg["tool_calls"].as_array().into_iter().flatten() {
        let f = &tc["function"];
        let Some(name) = f["name"].as_str() else { continue };
        let arguments = match &f["arguments"] {
            Value::String(a) => a.clone(),
            Value::Null => "{}".into(),
            other => other.to_string(),
        };
        let id = tc["id"].as_str().map(String::from).unwrap_or_else(new_call_id);
        acc.call(ToolCall { id, name: name.to_string(), arguments });
    }
    if v["done"].as_bool() == Some(true) {
        acc.prompt_tokens = v["prompt_eval_count"].as_u64();
        acc.stats.prompt_tokens = acc.prompt_tokens;
        acc.stats.gen_tokens = v["eval_count"].as_u64();
        acc.stats.prompt_ms = v["prompt_eval_duration"].as_f64().map(|ns| ns / 1e6);
        acc.stats.gen_ms = v["eval_duration"].as_f64().map(|ns| ns / 1e6);
        acc.truncated = v["done_reason"].as_str() == Some("length");
        return Ok(false);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::super::{complete, Looped};
    use super::*;
    use crate::mock_llm::{MockLlm, Reply};

    const LOOPING: &str = "Le réseau d'échange permet aux opérateurs de s'interconnecter localement, \
        ce qui réduit la latence et les coûts de transit pour tout le monde. ";

    #[derive(Default)]
    struct Streamed {
        text: String,
        reasoning: String,
    }

    /// Le faux serveur répond au format d'Ollama quand la requête vise `/api/chat`.
    async fn ollama(mock: &MockLlm, role: crate::types::RoleName, msgs: &[Message]) -> (Result<Completion>, Streamed) {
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
    async fn streams_text_reasoning_calls_and_stats() {
        let mock = MockLlm::start(|_, _| Reply {
            reasoning: "Je regarde le fichier. ".into(),
            content: "Je lis a.txt tout de suite.".into(),
            calls: vec![("read_file".into(), json!({"path": "a.txt"}).to_string())],
            ..Default::default()
        })
        .await;
        let (c, seen) = ollama(&mock, crate::types::RoleName::Main, &[Message::user("hi".into())]).await;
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
    async fn request_carries_history_and_retries_without_think() {
        // Modèle sans mode de réflexion : `think` refusé (400), on réessaie sans.
        let mock = MockLlm::start(|req, _| if req.get("think").is_some() { Reply::fail(400) } else { Reply::text("ok") }).await;
        let call = ToolCall { id: "call_1".into(), name: "read_file".into(), arguments: r#"{"path":"a.txt"}"#.into() };
        let msgs = [
            Message::user("lis a.txt".into()),
            Message { role: "assistant".into(), tool_calls: vec![call], ..Default::default() },
            Message::tool_result("call_1", "read_file", "contenu".into(), false),
        ];
        let (c, _) = ollama(&mock, crate::types::RoleName::Summary, &msgs).await;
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
    async fn looping_text_is_cut_and_the_stream_stops() {
        let full = format!("Voici l'article.\n\n{}", LOOPING.repeat(30));
        let reply = Reply { content: full.clone(), calls: vec![("write_file".into(), "{}".into())], ..Default::default() };
        let mock = MockLlm::start(move |_, _| reply.clone()).await;
        let (c, seen) = ollama(&mock, crate::types::RoleName::Main, &[Message::user("hi".into())]).await;
        let c = c.unwrap();
        assert_eq!(c.looped, Some(Looped::Text));
        assert_eq!(c.content.matches("réduit la latence").count(), 1, "{}", c.content);
        assert!(c.tool_calls.is_empty());
        // Lecture arrêtée à la boucle : ni la fin du texte, ni la ligne finale (mesures).
        assert!(seen.text.len() < full.len());
        assert_eq!(c.stats.gen_tokens, None);
    }

    #[tokio::test]
    async fn looping_reasoning_is_reported() {
        let mock = MockLlm::start(|_, _| Reply { reasoning: LOOPING.repeat(30), content: "ok".into(), ..Default::default() }).await;
        let (c, seen) = ollama(&mock, crate::types::RoleName::Main, &[Message::user("hi".into())]).await;
        let c = c.unwrap();
        assert_eq!(c.looped, Some(Looped::Reasoning));
        assert!(c.content.is_empty() && seen.text.is_empty());
    }

    #[tokio::test]
    async fn reports_stream_errors_and_truncation() {
        let mock = MockLlm::start(|_, n| {
            if n == 0 { Reply::stream_error("début", "plantage") } else { Reply { truncated: true, ..Reply::text("coupé") } }
        })
        .await;
        let (c, _) = ollama(&mock, crate::types::RoleName::Main, &[Message::user("hi".into())]).await;
        let e = format!("{:#}", c.err().unwrap());
        assert!(e.contains("erreur d'Ollama") && e.contains("plantage"), "{e}");
        let (c, _) = ollama(&mock, crate::types::RoleName::Main, &[Message::user("hi".into())]).await;
        assert!(c.unwrap().truncated);
    }

    /// Lignes telles qu'Ollama les envoie, lues sans passer par le réseau.
    #[test]
    fn reads_ndjson_lines() {
        let lines = [
            r#"{"message":{"role":"assistant","content":"","thinking":"Hmm."},"done":false}"#,
            r#"{"message":{"role":"assistant","content":"Je lis."},"done":false}"#,
            r#"{"message":{"role":"assistant","content":"","tool_calls":[{"function":{"name":"read_file","arguments":{"path":"a.txt"}}},{"function":{"name":"list_dir"}},{"function":{"arguments":{}}}]},"done":false}"#,
            "pas du JSON",
            r#"{"message":{"role":"assistant","content":""},"done":true,"done_reason":"length","prompt_eval_count":40,"eval_count":7,"prompt_eval_duration":2000000,"eval_duration":3000000}"#,
        ];
        let mut acc = Accumulator::new(|_| {});
        let read: Vec<bool> = lines.iter().map(|l| read_line(&mut acc, l).unwrap()).collect();
        assert_eq!(read, [true, true, true, true, false]);
        let c = acc.finish();
        assert_eq!(c.content, "Je lis.");
        // L'appel sans nom est ignoré ; arguments absents : objet vide.
        let calls: Vec<(&str, &str)> = c.tool_calls.iter().map(|t| (t.name.as_str(), t.arguments.as_str())).collect();
        assert_eq!(calls, [("read_file", r#"{"path":"a.txt"}"#), ("list_dir", "{}")]);
        assert_eq!((c.prompt_tokens, c.stats.gen_tokens), (Some(40), Some(7)));
        assert_eq!((c.stats.prompt_ms, c.stats.gen_ms), (Some(2.0), Some(3.0)));
        assert!(c.truncated);
    }
}
