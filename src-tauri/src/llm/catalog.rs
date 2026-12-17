//! Ce qu'un serveur dit d'un modèle dans sa liste `/models`. Le format d'OpenAI n'y met que le nom :
//! chaque fournisseur (Venice, OpenRouter, Refuseless, Mistral…) et vLLM ajoutent le reste à leur façon.

use super::ServerInfo;
use serde_json::Value;

/// Prix annoncés, en dollars par million de tokens.
#[derive(serde::Serialize, Clone, Debug, PartialEq)]
pub struct Price {
    pub input: f64,
    pub output: f64,
}

/// Le premier de ces chemins que `lit` comprend.
fn first<'a, T>(entry: &'a Value, paths: &[&str], lit: impl Fn(&'a Value) -> Option<T>) -> Option<T> {
    paths.iter().find_map(|p| entry.pointer(p).and_then(&lit))
}

/// Ce que l'entrée d'un modèle annonce ; rien de ce qu'elle tait n'est supposé.
pub(super) fn read(entry: &Value) -> ServerInfo {
    let count = |paths: &[&str]| first(entry, paths, Value::as_u64).filter(|n| *n > 0);
    let has = |path: &str, word: &str| entry.pointer(path).and_then(Value::as_array).map(|all| all.iter().any(|x| x == word));
    ServerInfo {
        context_window: count(&["/max_model_len", "/context_length", "/max_context_length", "/model_spec/availableContextTokens"]),
        max_output: count(&["/max_output_tokens", "/top_provider/max_completion_tokens", "/model_spec/maxCompletionTokens"]),
        tools: first(entry, &["/model_spec/capabilities/supportsFunctionCalling", "/capabilities/function_calling"], Value::as_bool)
            .or_else(|| has("/supported_parameters", "tools")),
        vision: first(entry, &["/vision", "/model_spec/capabilities/supportsVision", "/capabilities/vision"], Value::as_bool)
            .or_else(|| has("/architecture/input_modalities", "image")),
        price: price(entry),
        kind: entry.get("max_model_len").map(|_| "vLLM".into()),
        ..Default::default()
    }
}

fn price(entry: &Value) -> Option<Price> {
    let of = |per_million: &[&str], per_token: &str| {
        let written = |v: &Value| v.as_f64().or_else(|| v.as_str()?.parse().ok());
        // Négatif : OpenRouter le dit d'un modèle dont le prix dépend de celui qu'il choisit.
        first(entry, per_million, written).or_else(|| Some(entry.pointer(per_token).and_then(written)? * 1e6)).filter(|n| *n >= 0.0)
    };
    Some(Price {
        input: of(&["/model_spec/pricing/input/usd", "/pricing/input_per_m"], "/pricing/prompt")?,
        output: of(&["/model_spec/pricing/output/usd", "/pricing/output_per_m"], "/pricing/completion")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Extraits des vraies listes, le 17 décembre 2026.
    #[test]
    fn each_provider_is_read_in_its_own_words() {
        let venice = json!({ "id": "m", "context_length": 198000, "model_spec": {
            "pricing": { "input": { "usd": 0.55, "diem": 0.55 }, "output": { "usd": 2.65, "diem": 2.65 } },
            "availableContextTokens": 198000, "maxCompletionTokens": 16384,
            "capabilities": { "supportsFunctionCalling": true, "supportsVision": false } } });
        let openrouter = json!({ "id": "m", "context_length": 1048576,
            "architecture": { "input_modalities": ["text", "image"] },
            "pricing": { "prompt": "0.0000003", "completion": "0.0000012" },
            "top_provider": { "max_completion_tokens": 65536 },
            "supported_parameters": ["max_tokens", "temperature"] });
        let refuseless = json!({ "id": "m", "vision": true, "context_length": 1048576, "max_output_tokens": 131072,
            "pricing": { "currency": "USD", "input_per_m": 0.3, "output_per_m": 1.2 } });
        let read = |v: &Value| {
            let i = read(v);
            (i.context_window, i.max_output, i.tools, i.vision, i.price.map(|p| ((p.input * 100.0).round(), (p.output * 100.0).round())))
        };
        assert_eq!(read(&venice), (Some(198000), Some(16384), Some(true), Some(false), Some((55.0, 265.0))));
        assert_eq!(read(&openrouter), (Some(1048576), Some(65536), Some(false), Some(true), Some((30.0, 120.0))));
        assert_eq!(read(&refuseless), (Some(1048576), Some(131072), None, Some(true), Some((30.0, 120.0))));
        assert_eq!(read(&json!({ "id": "m", "pricing": { "prompt": "-1", "completion": "-1" } })), (None, None, None, None, None));
    }
}
