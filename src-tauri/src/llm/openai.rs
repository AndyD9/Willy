//! API compatible OpenAI (llama.cpp server, LM Studio, vLLM, Jan…) : flux SSE
//! (`data: {…}`), appels d'outil envoyés par fragments.

use super::server::is_llama_cpp;
use super::stream::{collect, Accumulator};
use super::{base, check_status, picture_parts, wire_messages, with_auth, Completion, Delta};
use crate::types::{Endpoint, Message};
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
    let body = request(ep, messages, tools);
    let resp = with_auth(http.post(format!("{}/chat/completions", base(&ep.base_url))), &ep.api_key)
        .json(&body)
        .send()
        .await?;
    let resp = check_status(resp).await?;
    collect(resp, cancel, on_delta, read_line).await
}

fn request(ep: &Endpoint, messages: &[Message], tools: &[Value]) -> Value {
    let msgs = wire_messages(
        messages,
        |m| {
            let mut o = json!({ "role": m.role, "content": m.wire_content() });
            if m.role == "user" && !m.pictures.is_empty() {
                o["content"] = picture_parts(&m.wire_content(), &m.pictures.iter().collect::<Vec<_>>());
            }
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
        },
        |note, pictures| json!({ "role": "user", "content": picture_parts(note, pictures) }),
    );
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
    body
}

/// Une ligne du flux SSE. Renvoie `false` pour fermer le flux.
fn read_line(acc: &mut Accumulator<impl FnMut(Delta)>, line: &str) -> Result<bool> {
    let Some(data) = line.strip_prefix("data:") else { return Ok(true) };
    let data = data.trim();
    if data == "[DONE]" {
        return Ok(false);
    }
    let Ok(v) = serde_json::from_str::<Value>(data) else { return Ok(true) };
    if let Some(err) = v.get("error") {
        bail!("erreur du modèle : {err}");
    }
    let stats = &mut acc.stats;
    if let Some(u) = v["usage"]["prompt_tokens"].as_u64() {
        acc.prompt_tokens = Some(u);
        stats.prompt_tokens = Some(u);
    }
    if let Some(u) = v["usage"]["completion_tokens"].as_u64() {
        stats.gen_tokens = Some(u);
    }
    if let Some(u) = v["usage"]["prompt_tokens_details"]["cached_tokens"].as_u64() {
        stats.cached_tokens = Some(u);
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
    let pp = &v["prompt_progress"];
    if let (Some(processed), Some(total)) = (pp["processed"].as_u64(), pp["total"].as_u64()) {
        acc.progress(processed, total, pp["cache"].as_u64().unwrap_or(0));
    }
    if v["choices"][0]["finish_reason"].as_str() == Some("length") {
        acc.truncated = true;
    }
    let delta = &v["choices"][0]["delta"];
    if let Some(t) = delta["content"].as_str() {
        acc.text(t);
    }
    for key in ["reasoning_content", "reasoning"] {
        if let Some(t) = delta[key].as_str() {
            acc.reasoning(t);
        }
    }
    for tc in delta["tool_calls"].as_array().into_iter().flatten() {
        let idx = tc["index"].as_u64().unwrap_or(0) as usize;
        let (f, args) = (&tc["function"], &tc["function"]["arguments"]);
        acc.call_fragment(idx, tc["id"].as_str(), f["name"].as_str(), args.as_str());
        if args.is_object() {
            acc.set_call_args(idx, args.to_string());
        }
    }
    // Boucle : on ferme la connexion, ce qui arrête aussi la génération côté serveur.
    Ok(!acc.looped())
}

#[cfg(test)]
mod tests {
    use super::super::{complete, server, Looped};
    use super::*;
    use crate::mock_llm::{MockLlm, Reply};

    /// Les images de deux résultats d'outils d'affilée partent dans un message de l'utilisateur
    /// placé après eux : un message d'outil ne peut pas en porter.
    #[test]
    fn tool_pictures_follow_the_tool_results_in_a_user_message() {
        let ep = crate::types::Settings::single("openai", "http://x/v1", "m", 8192).endpoint(crate::types::RoleName::Main);
        let picture = |data: &str| crate::images::Encoded { mime: "image/png", data: data.into() };
        let shot = |id: &str, data: &str| Message { pictures: vec![picture(data)], ..Message::tool_result(id, "read_file", "[image image/png]".into(), false) };
        // Une image jointe par l'utilisateur reste dans son message.
        let joined = Message { pictures: vec![picture("JJJJ")], ..Message::user("regarde".into()) };
        let msgs = [joined, shot("a", "AAAA"), shot("b", "BBBB"), Message::user("et alors ?".into()), shot("c", "CCCC")];
        let body = request(&ep, &msgs, &[]);
        let sent = body["messages"].as_array().unwrap();
        let roles: Vec<&str> = sent.iter().map(|m| m["role"].as_str().unwrap()).collect();
        assert_eq!(roles, ["user", "tool", "tool", "user", "user", "tool", "user"]);
        assert_eq!(sent[0]["content"][0]["text"], "regarde");
        assert_eq!(sent[0]["content"][1]["image_url"]["url"], "data:image/png;base64,JJJJ");
        assert_eq!(sent[1]["content"], "[image image/png]");
        let urls: Vec<&str> = sent[3]["content"].as_array().unwrap().iter().filter_map(|p| p["image_url"]["url"].as_str()).collect();
        assert_eq!(urls, ["data:image/png;base64,AAAA", "data:image/png;base64,BBBB"]);
        assert!(sent[3]["content"][0]["text"].as_str().unwrap().starts_with("[Willy] Images returned"));
        assert_eq!(sent[6]["content"][1]["image_url"]["url"], "data:image/png;base64,CCCC");
    }

    #[tokio::test]
    async fn asks_llama_cpp_for_prompt_progress() {
        let mock = MockLlm::start(|_, _| Reply::text("ok")).await;
        let ep = crate::types::Settings::single("openai", &mock.url, "m", 8192).endpoint(crate::types::RoleName::Main);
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
        server::remember_llama_cpp(&mock.url);
        let seen = run(ep).await;
        assert_eq!(mock.requests.lock().unwrap()[1]["return_progress"], json!(true));
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].2, 3);
        assert_eq!(seen[0].0, seen[0].1);
    }

    #[tokio::test]
    async fn sends_role_options_and_reads_timings() {
        let mock = MockLlm::start(|_, _| Reply::text("ok")).await;
        let mut ep = crate::types::Settings::single("openai", &mock.url, "m", 8192).endpoint(crate::types::RoleName::Summary);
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

    #[tokio::test]
    async fn reports_truncation_and_stream_errors() {
        let mock = MockLlm::start(|_, n| {
            if n == 0 { Reply { truncated: true, ..Reply::text("coupé") } } else { Reply::stream_error("début", "plantage") }
        })
        .await;
        let ep = crate::types::Settings::single("openai", &mock.url, "m", 8192).endpoint(crate::types::RoleName::Main);
        let (http, msgs, cancel) = (reqwest::Client::new(), [Message::user("hi".into())], CancellationToken::new());
        let c = complete(&http, &ep, &msgs, &[], &cancel, |_| {}).await.unwrap();
        assert!(c.truncated && c.looped.is_none());
        assert_eq!(c.content, "coupé");
        let e = format!("{:#}", complete(&http, &ep, &msgs, &[], &cancel, |_| {}).await.err().unwrap());
        assert!(e.contains("erreur du modèle") && e.contains("plantage"), "{e}");
    }

    /// Lignes SSE telles que llama.cpp les envoie : appels par fragments, usage à la fin.
    #[test]
    fn reads_fragmented_tool_calls_and_usage() {
        let lines = [
            r#"data: {"choices":[{"delta":{"reasoning_content":"Je lis."}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_a","function":{"name":"read_file","arguments":"{\"pa"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"th\":\"a.txt\"}"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":40,"completion_tokens":7}}"#,
            ": commentaire ignoré",
            "data: [DONE]",
        ];
        let mut reasoning = String::new();
        let mut acc = Accumulator::new(|d| {
            if let Delta::Reasoning(t) = d {
                reasoning.push_str(&t)
            }
        });
        let read: Vec<bool> = lines.iter().map(|l| read_line(&mut acc, l).unwrap()).collect();
        assert_eq!(read, [true, true, true, true, true, false]);
        let c = acc.finish();
        assert_eq!(reasoning, "Je lis.");
        assert_eq!(c.tool_calls.len(), 1);
        assert_eq!(c.tool_calls[0].id, "call_a");
        assert_eq!(c.tool_calls[0].arguments, r#"{"path":"a.txt"}"#);
        assert_eq!((c.prompt_tokens, c.stats.gen_tokens), (Some(40), Some(7)));
        assert!(c.looped.is_none() && !c.truncated);
    }

    #[test]
    fn looping_arguments_close_the_stream() {
        let chunk = "Le réseau d'échange permet aux opérateurs de s'interconnecter localement, \
            ce qui réduit la latence et les coûts de transit pour tout le monde. ";
        let mut acc = Accumulator::new(|_| {});
        let first = json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_a","function":{"name":"write_file","arguments":""}}]}}]});
        assert!(read_line(&mut acc, &format!("data: {first}")).unwrap());
        let next = json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":chunk}}]}}]});
        let line = format!("data: {next}");
        let mut lines = 0;
        while read_line(&mut acc, &line).unwrap() {
            lines += 1;
            assert!(lines < 100, "boucle non repérée");
        }
        let c = acc.finish();
        assert_eq!(c.looped, Some(Looped::ToolArgs("write_file".into())));
        assert!(c.tool_calls.is_empty());
    }
}
