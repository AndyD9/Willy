//! Ce qu'on demande au serveur hors génération : liste des modèles, et ce qu'il sait de
//! lui-même (contexte par requête, slots), relu avant chaque tour.

use super::catalog::{self, Price};
use super::{base, extras, fetch, with_auth, Refused};
use crate::types::{RoleName, Server, Settings};
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Délai pour lister les modèles : l'utilisateur l'a demandé et attend, mais une adresse qui ne répond pas
/// ne laisse pas « Vérification… » à l'écran.
const LIST_TIMEOUT: Duration = Duration::from_secs(20);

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
    /// `/v1/models` seulement : vLLM et les fournisseurs en ligne y décrivent leurs modèles.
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
    Ok(fetch(req).await?.json().await?)
}

/// Une liste de modèles lue en ligne, entrée par entrée.
type Catalog = Vec<Value>;

/// Les listes lues en ligne, par adresse : des centaines de modèles, qu'on ne relit pas à chaque message.
/// Un serveur de la maison est relu à chaque fois : il change de modèle quand on le relance.
static CATALOGS: LazyLock<Mutex<HashMap<String, (Catalog, Instant)>>> = LazyLock::new(Default::default);

fn known_catalog(base: &str) -> Option<Catalog> {
    let all = CATALOGS.lock().unwrap();
    let (list, seen) = all.get(base)?;
    (seen.elapsed() < UNKNOWN_TTL).then(|| list.clone())
}

fn keep_catalog(base: &str, list: &[Value]) {
    if base.starts_with("https://") && !list.is_empty() {
        CATALOGS.lock().unwrap().insert(base.into(), (list.to_vec(), Instant::now()));
    }
}

/// Un modèle qui écrit du texte ou des vecteurs ; un fournisseur liste aussi ceux d'image, de son ou de vidéo.
fn writes_text(entry: &Value) -> bool {
    let kind = entry["type"].as_str().is_none_or(|t| !["image", "inpaint", "upscale", "video", "music", "tts", "asr"].contains(&t));
    let output = entry["architecture"]["output_modalities"].as_array();
    kind && output.is_none_or(|all| all.iter().any(|o| o == "text" || o == "embeddings"))
}

/// Une clé refusée se dit ici, plutôt qu'au premier message. Tout autre échec ne prouve rien contre elle.
async fn check_key(http: &reqwest::Client, s: &Server) -> Result<()> {
    let Some(path) = extras::key_check(&s.base_url).filter(|_| !s.api_key.trim().is_empty()) else { return Ok(()) };
    let asked = get_json(with_auth(http.get(format!("{}/{path}", base(&s.base_url))), &s.api_key).timeout(LIST_TIMEOUT)).await;
    match asked {
        Err(e) if e.downcast_ref::<Refused>().is_some_and(|r| r.status == 401) => Err(e),
        _ => Ok(()),
    }
}

pub async fn list_models(http: &reqwest::Client, s: &Server) -> Result<Vec<String>> {
    let base = base(&s.base_url);
    let mut names: Vec<String> = if s.provider == "ollama" {
        let v = get_json(http.get(format!("{base}/api/tags")).timeout(LIST_TIMEOUT)).await?;
        v["models"]
            .as_array()
            .map(|a| a.iter().filter_map(|m| m["name"].as_str().map(String::from)).collect())
            .unwrap_or_default()
    } else {
        check_key(http, s).await?;
        let v = get_json(with_auth(http.get(format!("{base}/models")), &s.api_key).timeout(LIST_TIMEOUT)).await?;
        let list = v["data"].as_array().map(Vec::as_slice).unwrap_or_default();
        keep_catalog(&base, list);
        list.iter().filter(|m| writes_text(m)).filter_map(|m| m["id"].as_str().map(String::from)).collect()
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
    /// Le modèle sait appeler des outils, quand le serveur le dit.
    pub tools: Option<bool>,
    /// Tokens que le modèle peut écrire dans une réponse, au plus.
    pub max_output: Option<u64>,
    pub price: Option<Price>,
}

fn fit(n: u64) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl ServerInfo {
    /// Le contexte à utiliser avec ce modèle, d'après ce que le serveur annonce ; `current` s'il n'annonce rien.
    pub fn context_for(&self, current: u32) -> u32 {
        let window = self.announced(current);
        self.max_context.filter(|m| *m > 0).map_or(window, |m| window.min(fit(m)))
    }

    /// Le contexte avec lequel le serveur tourne, sinon `current`.
    fn announced(&self, current: u32) -> u32 {
        self.context_window.filter(|c| *c > 0).map_or(current, fit)
    }

    /// Reporte ce que le serveur annonce dans ses réglages. Renvoie true si quelque chose a changé. La
    /// limite d'un modèle (`max_context`) n'y entre pas : le contexte demandé resterait au plus petit
    /// modèle essayé. Elle va au rôle qui l'emploie (voir `sync_servers`).
    pub fn apply(&self, s: &mut Server) -> bool {
        let before = (s.context_window, s.slots);
        s.context_window = self.announced(s.context_window);
        if let Some(n) = self.slots.filter(|n| *n > 0) {
            s.slots = fit(n);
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
    if fresh {
        CATALOGS.lock().unwrap().remove(&b);
    }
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
        // D'après le modèle de conversation livré avec les poids.
        tools: v["chat_template_caps"]["supports_tools"].as_bool(),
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

/// Serveur compatible OpenAI sans rien de plus : ce qu'il dit du modèle dans `/v1/models` (voir
/// `catalog.rs`). None seulement s'il ne répond pas.
async fn models_info(http: &reqwest::Client, s: &Server, base: &str, model: &str) -> Option<ServerInfo> {
    let list = match known_catalog(base) {
        Some(list) => list,
        None => {
            let v = probe(with_auth(http.get(format!("{base}/models")), &s.api_key)).await?;
            let list = v["data"].as_array().cloned().unwrap_or_default();
            keep_catalog(base, &list);
            list
        }
    };
    Some(pick(&list, model, |_| list.len() == 1).map(catalog::read).unwrap_or_default())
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
        let can = |what: &str| v["capabilities"].as_array().map(|c| c.iter().any(|x| x == what));
        (info.vision, info.tools) = (can("vision"), can("tools"));
    }
    info
}

/// Ce qu'un serveur dit d'un modèle, en plus de son contexte : images, outils, longueur de réponse.
type Told = (Option<bool>, Option<bool>, Option<u32>);

fn told_by(info: &ServerInfo) -> Told {
    (info.vision, info.tools, info.max_output.and_then(|n| u32::try_from(n).ok()))
}

/// Avant un tour : met les serveurs des agents d'accord avec ce qu'ils annoncent (contexte par
/// requête, slots), pour que la gestion du contexte et les sous-agents en parallèle suivent le
/// serveur tel qu'il tourne, pas tel qu'il était le jour des réglages. Renvoie true si les
/// réglages ont changé.
///
/// Chaque rôle retient aussi ce que le serveur dit de son modèle : images, outils, longueur de réponse.
///
/// Le contexte d'un serveur est celui du modèle de son premier rôle (l'agent principal d'abord).
/// Un autre rôle qui y utilise un autre modèle garde le sien à part : LM Studio et Ollama ont un
/// contexte par modèle.
pub async fn sync_servers(http: &reqwest::Client, settings: &mut Settings) -> bool {
    // Par serveur : le modèle qui a fixé son contexte, le contexte demandé avant cette lecture, et le
    // contexte propre à ce modèle s'il en accepte moins.
    let mut first: HashMap<String, (String, u32, Option<u32>, Told)> = HashMap::new();
    let mut changed = false;
    for role in RoleName::AGENTS {
        let (server, model) = settings.role_target(role);
        let (own, told) = match first.get(&server.id) {
            Some((primary, _, own, told)) if *primary == model => (*own, *told),
            Some((_, asked, ..)) => {
                let info = server_info(http, &server, &model, false).await;
                let shared = settings.server(&server.id).map_or(*asked, |s| s.context_window);
                (Some(info.context_for(*asked)).filter(|own| *own != shared), told_by(&info))
            }
            None => {
                let info = server_info(http, &server, &model, false).await;
                let told = told_by(&info);
                let mut own = None;
                if let Some(s) = settings.servers.iter_mut().find(|s| s.id == server.id) {
                    changed |= info.apply(s);
                    own = Some(info.context_for(s.context_window)).filter(|own| *own != s.context_window);
                }
                first.insert(server.id.clone(), (model.clone(), server.context_window, own, told));
                (own, told)
            }
        };
        let r = settings.role_mut(role);
        let (vision, tools, max_output) = told;
        // Un serveur qui ne dit rien des outils laisse la réponse de l'essai fait dans les réglages.
        let now = (own, vision, tools.or(r.tools), max_output);
        changed |= (r.context_window, r.vision, r.tools, r.max_output) != now;
        (r.context_window, r.vision, r.tools, r.max_output) = now;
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

    /// Les vraies listes des fournisseurs, publiques et sans clé : `cargo test real_catalogs -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn real_catalogs_describe_their_models() {
        let http = reqwest::Client::new();
        for (url, model) in [("https://api.venice.ai/api/v1", "z-ai-glm-5-3"), ("https://openrouter.ai/api/v1", "openai/gpt-oss-120b")] {
            let s = Server { provider: "openai".into(), base_url: url.into(), ..Server::default() };
            let names = list_models(&http, &s).await.unwrap();
            let info = server_info(&http, &s, model, false).await;
            println!("{url} : {} modèles, {model} : {info:?}", names.len());
            let wrong = Server { api_key: "cle-bidon-pour-un-essai".into(), ..s.clone() };
            assert!(list_models(&http, &wrong).await.unwrap_err().to_string().contains("401"));
            assert!(names.iter().any(|n| n == model) && info.context_window.is_some() && info.tools == Some(true) && info.price.is_some());
        }
    }

    /// Nécessite un serveur de modèles local : `cargo test real_model_calls -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn real_model_calls_a_tool_when_asked() {
        let settings = crate::types::test_settings();
        let model = settings.roles.main.model.clone();
        assert!(crate::llm::try_tools(&reqwest::Client::new(), &settings.servers[0], &model).await.unwrap());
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

    /// Un fournisseur en ligne décrit chaque modèle : contexte, outils, longueur de réponse.
    #[tokio::test]
    async fn a_provider_tells_what_the_model_of_each_role_can_do() {
        let url = serve(&[(
            "/v1/models",
            r#"{"data":[{"id":"grand","type":"text","context_length":200000,"model_spec":{"maxCompletionTokens":4096,"capabilities":{"supportsFunctionCalling":false}}},
                        {"id":"muet","context_length":50000},{"id":"dessin","type":"image"}]}"#,
        )])
        .await;
        let http = reqwest::Client::new();
        assert_eq!(list_models(&http, &openai_server(&url)).await.unwrap(), ["grand", "muet"]);
        let mut settings = Settings::single("openai", &format!("{url}/v1"), "grand", 8192);
        settings.roles.subagent = crate::types::Role { model: "muet".into(), tools: Some(false), ..Default::default() };
        assert!(sync_servers(&http, &mut settings).await);
        let (main, sub) = (settings.endpoint(RoleName::Main), settings.endpoint(RoleName::Subagent));
        assert_eq!((main.context_window, main.max_tokens, main.chat_only), (200000, Some(4096), true));
        // Le serveur ne dit rien de celui-ci : la réponse de l'essai reste.
        assert_eq!((sub.context_window, sub.max_tokens, sub.chat_only), (50000, Some(crate::types::AGENT_MAX_TOKENS), true));
        assert!(!sync_servers(&http, &mut settings).await);
    }

    #[tokio::test]
    async fn ollama_context_is_capped_by_the_model() {
        let url = serve(&[("/api/show", r#"{"model_info":{"general.architecture":"qwen","qwen.context_length":8192}}"#)]).await;
        let mut s = Server { provider: "ollama".into(), base_url: url, context_window: 16384, ..Server::default() };
        let info = server_info(&reqwest::Client::new(), &s, "qwen", false).await;
        assert_eq!((info.context_window, info.max_context), (None, Some(8192)));
        assert_eq!(info.context_for(16384), 8192);
        // Un contexte demandé plus petit que la limite du modèle est gardé.
        assert_eq!(info.context_for(4096), 4096);

        // Le petit modèle travaille avec sa limite ; le contexte demandé reste pour le suivant.
        let mut settings = Settings::single("ollama", &s.base_url, "petit", 16384);
        assert!(sync_servers(&reqwest::Client::new(), &mut settings).await);
        assert_eq!((settings.servers[0].context_window, settings.endpoint(RoleName::Main).context_window), (16384, 8192));
        assert_eq!(settings.endpoint(RoleName::Subagent).context_window, 8192);
        assert!(!sync_servers(&reqwest::Client::new(), &mut settings).await);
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
