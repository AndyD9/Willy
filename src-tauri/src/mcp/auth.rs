//! Connexion OAuth aux serveurs MCP distants (Figma, Notion, Linear…), comme le prévoit MCP :
//! le serveur répond 401, annonce son serveur d'autorisation, Willy s'y enregistre comme client
//! public, ouvre le navigateur, et reçoit le code sur une adresse locale (PKCE).
//!
//! Les jetons sont gardés dans le rangement des secrets (`secrets.rs` : le trousseau du système),
//! une entrée par adresse de serveur, et renouvelés avant leur expiration.

use super::*;
use base64::Engine;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

/// Temps laissé à l'utilisateur pour se connecter dans le navigateur.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);

const HTTP_TIMEOUT: Duration = Duration::from_secs(20);

/// Port de l'adresse de retour d'un client enregistré à la main, s'il n'en précise pas : le
/// service n'accepte que l'adresse exacte qu'on lui a déclarée.
pub const DEFAULT_CALLBACK_PORT: u16 = 47324;

/// Un jeton est renouvelé s'il expire dans moins de temps que ça.
const EXPIRY_MARGIN: u64 = 60;

/// Le serveur demande une connexion (401) et Willy n'a pas de jeton valable pour lui.
#[derive(Debug)]
pub struct AuthRequired {
    /// En-tête `WWW-Authenticate` de la réponse : il dit où trouver le serveur d'autorisation.
    pub www_authenticate: Option<String>,
}

impl std::fmt::Display for AuthRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("connexion requise : Réglages → Connecteurs → « Se connecter »")
    }
}

impl std::error::Error for AuthRequired {}

/// Ce qu'il faut pour appeler un serveur et renouveler son jeton.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    client_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    client_secret: Option<String>,
    /// Le secret part dans l'en-tête `Authorization` plutôt que dans le formulaire.
    #[serde(default)]
    basic: bool,
    token_endpoint: String,
    access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refresh_token: Option<String>,
    /// Secondes Unix ; 0 si le serveur n'a pas donné de durée.
    #[serde(default)]
    expires_at: u64,
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Les connexions enregistrées, par adresse de serveur, dans le rangement des secrets.
pub struct AuthStore {
    secrets: Arc<crate::secrets::SecretStore>,
    /// Un seul renouvellement à la fois : un jeton de renouvellement ne sert souvent qu'une fois.
    refreshing: tokio::sync::Mutex<()>,
}

impl Default for AuthStore {
    fn default() -> Self {
        Self::in_store(crate::secrets::store())
    }
}

/// Clé d'une connexion dans le rangement des secrets.
fn secret_key(url: &str) -> String {
    format!("mcp-auth:{url}")
}

impl AuthStore {
    pub fn in_store(secrets: Arc<crate::secrets::SecretStore>) -> Self {
        AuthStore { secrets, refreshing: Default::default() }
    }

    fn get(&self, url: &str) -> Option<Grant> {
        serde_json::from_str(&self.secrets.get(&secret_key(url))?).ok()
    }

    fn put(&self, url: &str, grant: Grant) -> Result<()> {
        self.secrets.put(&secret_key(url), &serde_json::to_string(&grant)?)
    }

    pub fn has(&self, url: &str) -> bool {
        self.get(url).is_some()
    }

    /// Oublie la connexion à un serveur.
    pub fn remove(&self, url: &str) -> Result<()> {
        self.secrets.remove(&secret_key(url))
    }

    /// Le jeton à envoyer à ce serveur, renouvelé s'il arrive à expiration (ou si `force` : le
    /// serveur vient de le refuser). `None` sans connexion, ou si le renouvellement a échoué.
    pub(super) async fn bearer(&self, http: &reqwest::Client, url: &str, force: bool) -> Option<String> {
        let grant = self.get(url)?;
        let stale = |g: &Grant| g.expires_at != 0 && now() + EXPIRY_MARGIN >= g.expires_at;
        if !force && !stale(&grant) {
            return Some(grant.access_token);
        }
        let _guard = self.refreshing.lock().await;
        // Une autre requête l'a peut-être renouvelé pendant l'attente.
        let current = self.get(url)?;
        if current.access_token != grant.access_token && !stale(&current) {
            return Some(current.access_token);
        }
        let Some(refresh_token) = current.refresh_token.clone() else {
            return (!force).then_some(current.access_token);
        };
        let form = [("grant_type", "refresh_token"), ("refresh_token", refresh_token.as_str()), ("resource", url)];
        match token_request(http, &current, &form).await {
            Ok(mut fresh) => {
                // Un serveur qui ne renvoie pas de nouveau jeton de renouvellement garde l'ancien.
                fresh.refresh_token = fresh.refresh_token.or(Some(refresh_token));
                let token = fresh.access_token.clone();
                self.put(url, fresh).ok()?;
                Some(token)
            }
            Err(_) if force => None,
            Err(_) => Some(current.access_token),
        }
    }
}

/// Appel au point d'accès des jetons ; `base` donne le client, la réponse complète le reste.
async fn token_request(http: &reqwest::Client, base: &Grant, form: &[(&str, &str)]) -> Result<Grant> {
    let mut pairs: Vec<(&str, &str)> = form.to_vec();
    pairs.push(("client_id", &base.client_id));
    if let (Some(secret), false) = (&base.client_secret, base.basic) {
        pairs.push(("client_secret", secret));
    }
    let body = reqwest::Url::parse_with_params("http://x/", &pairs)?.query().unwrap_or_default().to_string();
    let mut req = http
        .post(&base.token_endpoint)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("Accept", "application/json")
        .timeout(HTTP_TIMEOUT)
        .body(body);
    if let (Some(secret), true) = (&base.client_secret, base.basic) {
        let pair = base64::engine::general_purpose::STANDARD.encode(format!("{}:{secret}", base.client_id));
        req = req.header("Authorization", format!("Basic {pair}"));
    }
    let resp = req.send().await?;
    let status = resp.status();
    let v: Value = resp.json().await.unwrap_or(Value::Null);
    let Some(access_token) = v["access_token"].as_str() else {
        let why = v["error_description"].as_str().or(v["error"].as_str()).unwrap_or("réponse sans jeton");
        bail!("le serveur d'autorisation a refusé ({status}) : {why}");
    };
    Ok(Grant {
        access_token: access_token.to_string(),
        refresh_token: v["refresh_token"].as_str().map(String::from),
        expires_at: v["expires_in"].as_u64().map_or(0, |s| now() + s),
        ..base.clone()
    })
}

/// Valeur d'un paramètre de `WWW-Authenticate` (`clé="valeur"`).
pub(super) fn challenge_param(header: &str, key: &str) -> Option<String> {
    let start = header.find(&format!("{key}=\""))? + key.len() + 2;
    let end = header[start..].find('"')?;
    Some(header[start..start + end].to_string())
}

/// Une adresse que le serveur annonce n'est suivie que si elle est en https, ou locale.
fn trusted(url: &str) -> Result<reqwest::Url> {
    let u = reqwest::Url::parse(url).map_err(|_| anyhow!("adresse invalide annoncée par le serveur : {url}"))?;
    let local = matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    if u.scheme() == "https" || (u.scheme() == "http" && local) {
        Ok(u)
    } else {
        bail!("adresse refusée (ni https ni locale) : {url}")
    }
}

async fn get_json(http: &reqwest::Client, url: &str) -> Option<Value> {
    let resp = http.get(trusted(url).ok()?).header("Accept", "application/json").timeout(HTTP_TIMEOUT).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json().await.ok()
}

fn origin(u: &reqwest::Url) -> String {
    u.origin().ascii_serialization()
}

/// Les points d'accès OAuth d'un serveur MCP, et le périmètre à demander.
struct Endpoints {
    authorization: String,
    token: String,
    registration: Option<String>,
    /// Le serveur d'autorisation veut un client avec secret (pas de client public).
    confidential: bool,
    basic: bool,
    scope: Option<String>,
}

async fn discover(http: &reqwest::Client, server_url: &str, www_authenticate: Option<&str>) -> Result<Endpoints> {
    let server = reqwest::Url::parse(server_url)?;
    let base = origin(&server);
    let path = server.path().trim_end_matches('/');
    // 1. Le serveur MCP dit quel serveur d'autorisation le protège (RFC 9728).
    let mut candidates: Vec<String> = www_authenticate.and_then(|h| challenge_param(h, "resource_metadata")).into_iter().collect();
    candidates.push(format!("{base}/.well-known/oauth-protected-resource{path}"));
    candidates.push(format!("{base}/.well-known/oauth-protected-resource"));
    let mut resource = Value::Null;
    for c in &candidates {
        if let Some(v) = get_json(http, c).await {
            resource = v;
            break;
        }
    }
    let scope = www_authenticate.and_then(|h| challenge_param(h, "scope")).or_else(|| {
        let all: Vec<&str> = resource["scopes_supported"].as_array()?.iter().filter_map(|s| s.as_str()).collect();
        (!all.is_empty()).then(|| all.join(" "))
    });
    // 2. Ce serveur d'autorisation publie ses points d'accès (RFC 8414, ou OpenID Connect). Sans
    //    annonce, on suppose que le serveur MCP fait aussi l'autorisation (première version de MCP).
    let issuer = resource["authorization_servers"][0].as_str().unwrap_or(&base).trim_end_matches('/').to_string();
    let issuer_url = trusted(&issuer)?;
    let (o, p) = (origin(&issuer_url), issuer_url.path().trim_end_matches('/').to_string());
    let mut candidates = Vec::new();
    if !p.is_empty() {
        candidates.push(format!("{o}/.well-known/oauth-authorization-server{p}"));
        candidates.push(format!("{o}/.well-known/openid-configuration{p}"));
        candidates.push(format!("{o}{p}/.well-known/openid-configuration"));
    }
    candidates.push(format!("{o}/.well-known/oauth-authorization-server"));
    candidates.push(format!("{o}/.well-known/openid-configuration"));
    candidates.push(format!("{base}/.well-known/oauth-authorization-server"));
    for c in &candidates {
        let Some(v) = get_json(http, c).await else { continue };
        let (Some(authorization), Some(token)) = (v["authorization_endpoint"].as_str(), v["token_endpoint"].as_str()) else { continue };
        let methods: Vec<&str> =
            v["token_endpoint_auth_methods_supported"].as_array().map(|a| a.iter().filter_map(|m| m.as_str()).collect()).unwrap_or_default();
        let confidential = !methods.is_empty() && !methods.contains(&"none");
        return Ok(Endpoints {
            authorization: trusted(authorization)?.to_string(),
            token: trusted(token)?.to_string(),
            registration: v["registration_endpoint"].as_str().map(|r| trusted(r).map(String::from)).transpose()?,
            confidential,
            basic: confidential && !methods.contains(&"client_secret_post"),
            scope,
        });
    }
    bail!("ce serveur n'annonce pas de connexion OAuth : s'il attend un jeton, mets-le dans l'en-tête Authorization de sa configuration")
}

/// Enregistre Willy comme client du serveur d'autorisation (RFC 7591).
async fn register(http: &reqwest::Client, ep: &Endpoints, redirect_uri: &str) -> Result<(String, Option<String>)> {
    let Some(registration) = &ep.registration else {
        bail!(
            "ce serveur n'enregistre pas ses clients tout seul : crée une application OAuth chez le service, avec \
             l'adresse de retour http://127.0.0.1:{DEFAULT_CALLBACK_PORT}/callback, puis donne son identifiant au \
             connecteur (clé « oauth » : {{ \"clientId\": \"…\" }} dans sa configuration)"
        );
    };
    let method = match (ep.confidential, ep.basic) {
        (false, _) => "none",
        (true, false) => "client_secret_post",
        (true, true) => "client_secret_basic",
    };
    let resp = http
        .post(registration)
        .timeout(HTTP_TIMEOUT)
        .json(&json!({
            "client_name": "WillyAgent",
            "redirect_uris": [redirect_uri],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": method,
        }))
        .send()
        .await?;
    let status = resp.status();
    let v: Value = resp.json().await.unwrap_or(Value::Null);
    let Some(client_id) = v["client_id"].as_str() else {
        let why = v["error_description"].as_str().or(v["error"].as_str()).unwrap_or("pas d'identifiant de client");
        bail!("le serveur a refusé d'enregistrer Willy comme client ({status}) : {why}");
    };
    Ok((client_id.to_string(), v["client_secret"].as_str().map(String::from)))
}

fn random() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// Connexion complète à un serveur MCP : découverte, enregistrement, navigateur, jeton.
/// `open` ouvre l'adresse d'autorisation dans le navigateur de l'utilisateur.
pub(super) async fn login(
    http: &reqwest::Client,
    store: &AuthStore,
    server_url: &str,
    www_authenticate: Option<&str>,
    client: Option<&OAuthClient>,
    open: impl FnOnce(&str) -> Result<()>,
    cancel: &CancellationToken,
) -> Result<()> {
    let ep = discover(http, server_url, www_authenticate).await?;
    // Un client enregistré à la main revient sur le port déclaré au service ; sinon, n'importe lequel.
    let port = client.map_or(0, |c| c.callback_port.unwrap_or(DEFAULT_CALLBACK_PORT));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .with_context(|| format!("impossible d'ouvrir le port local {port} pour le retour du navigateur"))?;
    let redirect_uri = format!("http://127.0.0.1:{}/callback", listener.local_addr()?.port());
    let (client_id, client_secret) = match client {
        Some(c) => (c.client_id.clone(), c.client_secret.clone()),
        None => register(http, &ep, &redirect_uri).await?,
    };

    let verifier = format!("{}{}", random(), random());
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = random();
    let mut url = reqwest::Url::parse(&ep.authorization)?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("response_type", "code")
            .append_pair("client_id", &client_id)
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &state)
            .append_pair("resource", server_url);
        if let Some(scope) = &ep.scope {
            q.append_pair("scope", scope);
        }
    }
    open(url.as_str())?;

    let code = tokio::select! {
        r = tokio::time::timeout(LOGIN_TIMEOUT, wait_for_code(&listener, &state)) => {
            r.map_err(|_| anyhow!("connexion abandonnée : pas de retour du navigateur en {} min", LOGIN_TIMEOUT.as_secs() / 60))??
        }
        _ = cancel.cancelled() => bail!("connexion annulée"),
    };
    let base = Grant { client_id, client_secret, basic: ep.basic, token_endpoint: ep.token, ..Default::default() };
    let form = [
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", redirect_uri.as_str()),
        ("code_verifier", verifier.as_str()),
        ("resource", server_url),
    ];
    store.put(server_url, token_request(http, &base, &form).await?)
}

/// Attend que le navigateur revienne sur l'adresse locale avec le code d'autorisation.
async fn wait_for_code(listener: &tokio::net::TcpListener, state: &str) -> Result<String> {
    loop {
        let (mut sock, _) = listener.accept().await?;
        let mut buf = vec![0u8; 8192];
        let mut n = 0;
        while n < buf.len() && !buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
            match sock.read(&mut buf[n..]).await {
                Ok(0) | Err(_) => break,
                Ok(k) => n += k,
            }
        }
        let head = String::from_utf8_lossy(&buf[..n]).to_string();
        let target = head.split_whitespace().nth(1).unwrap_or("/");
        let Ok(url) = reqwest::Url::parse(&format!("http://127.0.0.1{target}")) else { continue };
        let param = |k: &str| url.query_pairs().find(|(key, _)| key == k).map(|(_, v)| v.to_string());
        // Le navigateur demande aussi /favicon.ico ; une autre page peut tenter sa chance sans le bon `state`.
        let outcome = if url.path() != "/callback" || param("state").as_deref() != Some(state) {
            None
        } else if let Some(code) = param("code") {
            Some(Ok(code))
        } else {
            let why = param("error_description").or_else(|| param("error")).unwrap_or_else(|| "pas de code".into());
            Some(Err(anyhow!("connexion refusée : {why}")))
        };
        let (status, message) = match &outcome {
            None => ("404 Not Found", "Cette page ne correspond à aucune connexion en cours."),
            Some(Ok(_)) => ("200 OK", "Connexion réussie. Tu peux fermer cet onglet et revenir à Willy."),
            Some(Err(_)) => ("400 Bad Request", "La connexion a échoué. Reviens à Willy pour voir pourquoi."),
        };
        let page = format!(
            "<!doctype html><meta charset=\"utf-8\"><title>WillyAgent</title>\
             <body style=\"font-family:system-ui;background:#0a0a0a;color:#eee;padding:3rem\"><p>{message}</p></body>"
        );
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{page}",
            page.len()
        );
        let _ = sock.write_all(reply.as_bytes()).await;
        let _ = sock.shutdown().await;
        if let Some(r) = outcome {
            return r;
        }
    }
}
