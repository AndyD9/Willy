//! Ce qu'on demande au serveur hors génération : liste des modèles, et ce qu'il sait de
//! lui-même (llama.cpp).

use super::{base, check_status, with_auth};
use crate::types::Server;
use anyhow::Result;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

/// Adresses reconnues comme des serveurs llama.cpp (par `server_info`) : eux seuls reçoivent
/// `return_progress`, qu'un serveur strict pourrait refuser.
static LLAMA_CPP: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

pub(super) fn is_llama_cpp(base_url: &str) -> bool {
    LLAMA_CPP.lock().unwrap().contains(&base(base_url))
}

pub(super) fn remember_llama_cpp(base_url: &str) {
    LLAMA_CPP.lock().unwrap().insert(base(base_url));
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
            remember_llama_cpp(&b);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Nécessite un serveur de modèles local (voir types::test_settings) : `cargo test -- --ignored`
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
}
