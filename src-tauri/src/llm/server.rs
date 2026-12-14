//! Ce qu'on demande au serveur hors génération : liste des modèles, et ce qu'il sait de
//! lui-même (contexte par requête, slots), relu avant chaque tour.

use super::{base, check_status, with_auth};
use crate::types::{RoleName, Server, Settings};
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Délai d'une question au serveur avant un tour : un serveur muet ne doit pas le retarder.
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
/// Un serveur sans rien de reconnaissable est réexaminé au bout de ce délai.
const UNKNOWN_TTL: Duration = Duration::from_secs(600);

/// Ce qu'on sait interroger derrière une API compatible OpenAI.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// `/props` : contexte par slot et nombre de slots.
    LlamaCpp,
    /// `/api/v0/models` : contexte du modèle chargé.
    LmStudio,
    /// `/v1/models` seulement (vLLM y annonce `max_model_len`).
    Other,
}

/// Type de chaque serveur déjà interrogé, par adresse. Seuls les serveurs llama.cpp reçoivent
/// `return_progress`, qu'un serveur strict pourrait refuser.
static KINDS: LazyLock<Mutex<HashMap<String, (Kind, Instant)>>> = LazyLock::new(Default::default);

fn known_kind(base_url: &str) -> Option<Kind> {
    let (kind, seen) = *KINDS.lock().unwrap().get(&base(base_url))?;
    (kind != Kind::Other || seen.elapsed() < UNKNOWN_TTL).then_some(kind)
}

fn remember(base_url: &str, kind: Kind) {
    KINDS.lock().unwrap().insert(base(base_url), (kind, Instant::now()));
}

pub(super) fn is_llama_cpp(base_url: &str) -> bool {
    known_kind(base_url) == Some(Kind::LlamaCpp)
}

#[cfg(test)]
pub(super) fn remember_llama_cpp(base_url: &str) {
    remember(base_url, Kind::LlamaCpp);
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

/// Ce que le serveur sait de lui-même.
#[derive(serde::Serialize, Default, Debug, PartialEq)]
pub struct ServerInfo {
    /// Contexte disponible par requête (par « slot » chez llama.cpp).
    pub context_window: Option<u64>,
    /// Contexte maximal du modèle, quand c'est Willy qui fixe le contexte (Ollama : `num_ctx`).
    pub max_context: Option<u64>,
    /// Nombre de requêtes que le serveur traite en parallèle (--parallel).
    pub slots: Option<u64>,
    pub kind: Option<String>,
    /// Le modèle lit les images, quand le serveur le dit.
    pub vision: Option<bool>,
}

impl ServerInfo {
    /// Le contexte à utiliser, d'après ce que le serveur annonce ; `current` s'il n'annonce rien.
    pub fn context_for(&self, current: u32) -> u32 {
        let fit = |v: u64| u32::try_from(v).unwrap_or(u32::MAX);
        let window = self.context_window.filter(|c| *c > 0).map_or(current, fit);
        self.max_context.filter(|m| *m > 0).map_or(window, |m| window.min(fit(m)))
    }

    /// Reporte ce que le serveur annonce dans ses réglages. Renvoie true si quelque chose a changé.
    pub fn apply(&self, s: &mut Server) -> bool {
        let before = (s.context_window, s.slots);
        s.context_window = self.context_for(s.context_window);
        if let Some(n) = self.slots.filter(|n| *n > 0) {
            s.slots = u32::try_from(n).unwrap_or(u32::MAX);
        }
        before != (s.context_window, s.slots)
    }
}

/// Interroge le serveur sur le contexte et les slots qu'il offre à `model` (vide : le modèle
/// chargé). `fresh` oublie le type de serveur déjà reconnu à cette adresse (réglages).
/// Un serveur muet ou inconnu ne donne rien : les réglages restent ce qu'ils sont.
pub async fn server_info(http: &reqwest::Client, s: &Server, model: &str, fresh: bool) -> ServerInfo {
    if s.provider == "ollama" {
        return ollama_info(http, s, model).await;
    }
    let b = base(&s.base_url);
    let root = b.strip_suffix("/v1").unwrap_or(&b);
    // Le type déjà reconnu d'abord ; s'il ne répond plus comme tel, on réexamine tout.
    let known = if fresh { None } else { known_kind(&b) };
    let all = [Kind::LlamaCpp, Kind::LmStudio, Kind::Other];
    for kind in known.into_iter().chain(all.into_iter().filter(|k| Some(*k) != known)) {
        let info = match kind {
            Kind::LlamaCpp => llama_cpp_info(http, s, root).await,
            Kind::LmStudio => lm_studio_info(http, s, root, model).await,
            Kind::Other => models_info(http, s, &b, model).await,
        };
        if let Some(info) = info {
            remember(&b, kind);
            return info;
        }
    }
    ServerInfo::default()
}

async fn probe(req: reqwest::RequestBuilder) -> Option<Value> {
    get_json(req.timeout(PROBE_TIMEOUT)).await.ok()
}

async fn llama_cpp_info(http: &reqwest::Client, s: &Server, root: &str) -> Option<ServerInfo> {
    let v = probe(with_auth(http.get(format!("{root}/props")), &s.api_key)).await?;
    let settings = &v["default_generation_settings"];
    if !settings.is_object() && v["total_slots"].is_null() {
        return None;
    }
    Some(ServerInfo {
        context_window: settings["n_ctx"].as_u64(),
        slots: v["total_slots"].as_u64(),
        kind: Some("llama.cpp".into()),
        // Vrai quand le serveur a été lancé avec le projecteur d'images du modèle (--mmproj).
        vision: v["modalities"]["vision"].as_bool(),
        ..Default::default()
    })
}

/// L'entrée de `model` dans une liste de modèles ; sinon la première qui convient.
fn pick<'a>(list: &'a [Value], model: &str, fallback: impl Fn(&Value) -> bool) -> Option<&'a Value> {
    list.iter().find(|m| m["id"] == model).or_else(|| list.iter().find(|m| fallback(m)))
}

async fn lm_studio_info(http: &reqwest::Client, s: &Server, root: &str, model: &str) -> Option<ServerInfo> {
    let v = probe(with_auth(http.get(format!("{root}/api/v0/models")), &s.api_key)).await?;
    let list = v["data"].as_array()?;
    if !list.iter().any(|m| m.get("max_context_length").is_some()) {
        return None;
    }
    let entry = pick(list, model, |m| m["state"] == "loaded" && m["type"] != "embeddings");
    Some(ServerInfo {
        // Modèle pas encore chargé : LM Studio choisira le contexte au chargement.
        context_window: entry.and_then(|m| m["loaded_context_length"].as_u64()),
        kind: Some("LM Studio".into()),
        vision: entry.and_then(|m| m["type"].as_str()).map(|t| t == "vlm"),
        ..Default::default()
    })
}

/// Serveur compatible OpenAI sans rien de plus : vLLM annonce `max_model_len` dans `/v1/models`.
/// None seulement si le serveur ne répond pas.
async fn models_info(http: &reqwest::Client, s: &Server, base: &str, model: &str) -> Option<ServerInfo> {
    let v = probe(with_auth(http.get(format!("{base}/models")), &s.api_key)).await?;
    let list = v["data"].as_array().map(Vec::as_slice).unwrap_or_default();
    let context = pick(list, model, |_| list.len() == 1).and_then(|m| m["max_model_len"].as_u64());
    Some(ServerInfo { context_window: context, kind: context.map(|_| "vLLM".into()), ..Default::default() })
}

/// Ollama : c'est Willy qui demande le contexte (`num_ctx`), dans la limite de ce que le modèle accepte.
async fn ollama_info(http: &reqwest::Client, s: &Server, model: &str) -> ServerInfo {
    let mut info = ServerInfo { kind: Some("ollama".into()), ..Default::default() };
    if model.trim().is_empty() {
        return info;
    }
    let req = http.post(format!("{}/api/show", base(&s.base_url))).json(&json!({ "model": model }));
    if let Some(v) = probe(req).await {
        info.max_context = v["model_info"]
            .as_object()
            .and_then(|o| o.iter().find(|(k, _)| k.ends_with(".context_length")))
            .and_then(|(_, n)| n.as_u64());
        info.vision = v["capabilities"].as_array().map(|c| c.iter().any(|x| x == "vision"));
    }
    info
}

/// Avant un tour : met les serveurs des agents d'accord avec ce qu'ils annoncent (contexte par
/// requête, slots), pour que la gestion du contexte et les sous-agents en parallèle suivent le
/// serveur tel qu'il tourne, pas tel qu'il était le jour des réglages. Renvoie true si les
/// réglages ont changé.
///
/// Chaque rôle retient aussi si son modèle lit les images, quand le serveur le dit.
///
/// Le contexte d'un serveur est celui du modèle de son premier rôle (l'agent principal d'abord).
/// Un autre rôle qui y utilise un autre modèle garde le sien à part : LM Studio et Ollama ont un
/// contexte par modèle.
pub async fn sync_servers(http: &reqwest::Client, settings: &mut Settings) -> bool {
    // Par serveur : le modèle qui a fixé son contexte, et le contexte demandé avant cette lecture.
    let mut first: HashMap<String, (String, u32, Option<bool>)> = HashMap::new();
    let mut changed = false;
    for role in RoleName::AGENTS {
        let (server, model) = settings.role_target(role);
        let (own, vision) = match first.get(&server.id) {
            Some((primary, _, vision)) if *primary == model => (None, *vision),
            Some((_, asked, _)) => {
                let info = server_info(http, &server, &model, false).await;
                let shared = settings.server(&server.id).map_or(*asked, |s| s.context_window);
                (Some(info.context_for(*asked)).filter(|own| *own != shared), info.vision)
            }
            None => {
                let info = server_info(http, &server, &model, false).await;
                first.insert(server.id.clone(), (model.clone(), server.context_window, info.vision));
                if let Some(s) = settings.servers.iter_mut().find(|s| s.id == server.id) {
                    changed |= info.apply(s);
                }
                (None, info.vision)
            }
        };
        let r = settings.role_mut(role);
        changed |= (r.context_window, r.vision) != (own, vision);
        (r.context_window, r.vision) = (own, vision);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nécessite un serveur de modèles local (voir types::test_settings) : `cargo test -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn detects_llama_cpp_server() {
        let s = crate::types::test_settings().servers[0].clone();
        let info = server_info(&reqwest::Client::new(), &s, "", true).await;
        println!("[{}] kind={:?} context_window={:?} slots={:?}", s.provider, info.kind, info.context_window, info.slots);
        if s.provider == "openai" {
            assert!(info.context_window.is_some() && info.slots.is_some());
        }
    }

    /// Serveur HTTP minimal : une réponse JSON par chemin, 404 pour le reste.
    async fn serve(routes: &'static [(&'static str, &'static str)]) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = head.split_whitespace().nth(1).unwrap_or("");
                let out = match routes.iter().find(|(p, _)| *p == path) {
                    Some((_, body)) => format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    ),
                    None => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
                };
                let _ = sock.write_all(out.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });
        url
    }

    fn openai_server(url: &str) -> Server {
        Server { provider: "openai".into(), base_url: format!("{url}/v1"), context_window: 8192, slots: 1, ..Server::default() }
    }

    #[tokio::test]
    async fn llama_cpp_gives_context_and_slots() {
        let url = serve(&[("/props", r#"{"default_generation_settings":{"n_ctx":32768},"total_slots":3,"modalities":{"vision":true}}"#)]).await;
        let mut s = openai_server(&url);
        let info = server_info(&reqwest::Client::new(), &s, "qwen", false).await;
        assert_eq!((info.context_window, info.slots, info.kind.as_deref()), (Some(32768), Some(3), Some("llama.cpp")));
        assert_eq!(info.vision, Some(true));

        // Avant un tour, chaque rôle d'agent retient que son modèle lit les images.
        let mut settings = Settings::single("openai", &s.base_url, "qwen", 8192);
        assert!(!settings.endpoint(RoleName::Main).vision);
        assert!(sync_servers(&reqwest::Client::new(), &mut settings).await);
        assert!(settings.endpoint(RoleName::Main).vision && settings.endpoint(RoleName::Subagent).vision);
        settings.roles.main.images = "off".into();
        assert!(!settings.endpoint(RoleName::Subagent).vision);
        assert!(is_llama_cpp(&s.base_url));
        assert!(info.apply(&mut s) && !info.apply(&mut s));
        assert_eq!((s.context_window, s.slots), (32768, 3));
    }

    #[tokio::test]
    async fn lm_studio_gives_the_loaded_context_of_the_model() {
        let url = serve(&[(
            "/api/v0/models",
            r#"{"data":[{"id":"a","state":"loaded","max_context_length":131072,"loaded_context_length":4096},
                        {"id":"b","state":"loaded","max_context_length":32768,"loaded_context_length":16384},
                        {"id":"c","state":"not-loaded","max_context_length":8192}]}"#,
        )])
        .await;
        let s = openai_server(&url);
        let http = reqwest::Client::new();
        let info = server_info(&http, &s, "b", false).await;
        assert_eq!((info.context_window, info.kind.as_deref()), (Some(16384), Some("LM Studio")));
        assert!(!is_llama_cpp(&s.base_url));
        // Modèle pas chargé : rien à reprendre, les réglages restent.
        assert_eq!(server_info(&http, &s, "c", false).await.context_window, None);
    }

    #[tokio::test]
    async fn vllm_gives_the_model_limit_and_an_unknown_server_changes_nothing() {
        let url = serve(&[("/v1/models", r#"{"data":[{"id":"m","max_model_len":65536}]}"#)]).await;
        let info = server_info(&reqwest::Client::new(), &openai_server(&url), "m", false).await;
        assert_eq!((info.context_window, info.slots), (Some(65536), None));

        let url = serve(&[("/v1/models", r#"{"data":[{"id":"m"}]}"#)]).await;
        let mut s = openai_server(&url);
        let info = server_info(&reqwest::Client::new(), &s, "m", false).await;
        assert_eq!(info, ServerInfo::default());
        assert!(!info.apply(&mut s));
        assert_eq!((s.context_window, s.slots), (8192, 1));
    }

    #[tokio::test]
    async fn ollama_context_is_capped_by_the_model() {
        let url = serve(&[("/api/show", r#"{"model_info":{"general.architecture":"qwen","qwen.context_length":8192}}"#)]).await;
        let mut s = Server { provider: "ollama".into(), base_url: url, context_window: 16384, ..Server::default() };
        let info = server_info(&reqwest::Client::new(), &s, "qwen", false).await;
        assert_eq!((info.context_window, info.max_context), (None, Some(8192)));
        assert!(info.apply(&mut s));
        assert_eq!(s.context_window, 8192);
        // Un contexte demandé plus petit que la limite du modèle est gardé.
        s.context_window = 4096;
        assert!(!info.apply(&mut s));
    }

    /// Deux modèles sur le même serveur : chaque rôle travaille avec le contexte du sien.
    #[tokio::test]
    async fn a_role_with_another_model_gets_its_own_context() {
        let url = serve(&[(
            "/api/v0/models",
            r#"{"data":[{"id":"big","state":"loaded","max_context_length":131072,"loaded_context_length":32768},
                        {"id":"small","state":"loaded","max_context_length":8192,"loaded_context_length":4096}]}"#,
        )])
        .await;
        let mut settings = Settings::single("openai", &format!("{url}/v1"), "big", 8192);
        settings.roles.subagent.model = "small".into();
        let http = reqwest::Client::new();
        assert!(sync_servers(&http, &mut settings).await);
        assert_eq!(settings.endpoint(RoleName::Main).context_window, 32768);
        assert_eq!(settings.endpoint(RoleName::Subagent).context_window, 4096);
        assert_eq!(settings.endpoint(RoleName::Summary).context_window, 32768);
        assert!(!sync_servers(&http, &mut settings).await);
        // Le sous-agent revient au modèle principal : plus de contexte à part.
        settings.roles.subagent.model.clear();
        assert!(sync_servers(&http, &mut settings).await);
        assert_eq!((settings.roles.subagent.context_window, settings.endpoint(RoleName::Subagent).context_window), (None, 32768));
    }

    #[tokio::test]
    async fn settings_follow_the_server_and_survive_a_silent_one() {
        let url = serve(&[("/props", r#"{"default_generation_settings":{"n_ctx":20000},"total_slots":2}"#)]).await;
        let mut settings = Settings::single("openai", &format!("{url}/v1"), "m", 8192);
        let http = reqwest::Client::new();
        assert!(sync_servers(&http, &mut settings).await);
        assert_eq!((settings.servers[0].context_window, settings.servers[0].slots), (20000, 2));
        assert!(!sync_servers(&http, &mut settings).await);
        // Personne à cette adresse : les réglages ne bougent pas.
        settings.servers[0].base_url = "http://127.0.0.1:9/v1".into();
        assert!(!sync_servers(&http, &mut settings).await);
        assert_eq!((settings.servers[0].context_window, settings.servers[0].slots), (20000, 2));
    }
}
