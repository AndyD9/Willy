//! Connexion OAuth aux serveurs MCP distants (Figma, Notion, Linear…), comme le prévoit MCP :
//! le serveur répond 401, annonce son serveur d'autorisation, Willy s'y enregistre comme client
//! public, ouvre le navigateur, et reçoit le code sur une adresse locale (PKCE).
//!
//! Les jetons sont rangés dans le trousseau du système (Trousseau de macOS, Gestionnaire
//! d'identifiants de Windows, Secret Service sous Linux), une entrée par adresse de serveur, et
//! renouvelés avant leur expiration. Sans trousseau utilisable, et en développement (un binaire
//! recompilé n'a plus accès aux entrées du précédent sans redemander), ils vont dans
//! `~/.willy/mcp-auth.json`, lisible par l'utilisateur seul.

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
pub const DEFAULT_CALLBACK_PORT: u16 = 47323;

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

/// Nom sous lequel les connexions apparaissent dans le trousseau du système.
const KEYCHAIN_SERVICE: &str = "Willy MCP";

/// Les connexions enregistrées, par adresse de serveur.
pub struct AuthStore {
    /// Fichier des connexions : le seul rangement sans trousseau, et là où les versions d'avant
    /// le trousseau les gardaient (elles en sont déplacées à la première lecture).
    path: PathBuf,
    keychain: bool,
    /// Un seul renouvellement à la fois : un jeton de renouvellement ne sert souvent qu'une fois.
    refreshing: tokio::sync::Mutex<()>,
}

impl Default for AuthStore {
    fn default() -> Self {
        AuthStore { keychain: !cfg!(debug_assertions), ..Self::at(crate::tools::willy_dir().join("mcp-auth.json")) }
    }
}

fn keychain_entry(url: &str) -> Option<keyring::Entry> {
    keyring::Entry::new(KEYCHAIN_SERVICE, url).ok()
}

impl AuthStore {
    /// Connexions rangées dans un fichier, sans trousseau.
    pub fn at(path: PathBuf) -> Self {
        AuthStore { path, keychain: false, refreshing: Default::default() }
    }

    fn read_file(&self) -> HashMap<String, Grant> {
        std::fs::read_to_string(&self.path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    /// Écrit le fichier des connexions ; vide, il est supprimé.
    fn write_file(&self, all: &HashMap<String, Grant>) -> Result<()> {
        if all.is_empty() {
            return match std::fs::remove_file(&self.path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                _ => Ok(()),
            };
        }
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        use std::io::Write;
        let mut file = options.open(&self.path).with_context(|| format!("impossible d'écrire {}", self.path.display()))?;
        file.write_all(serde_json::to_string_pretty(all)?.as_bytes())?;
        Ok(())
    }

    fn remove_from_file(&self, url: &str) -> Result<()> {
        let mut all = self.read_file();
        if all.remove(url).is_some() {
            self.write_file(&all)?;
        }
        Ok(())
    }

    fn get(&self, url: &str) -> Option<Grant> {
        if self.keychain
            && let Some(grant) = keychain_entry(url).and_then(|e| e.get_password().ok()).and_then(|json| serde_json::from_str(&json).ok())
        {
            return Some(grant);
        }
        let grant = self.read_file().remove(url)?;
        // Une connexion restée dans le fichier (version précédente, trousseau alors indisponible)
        // rejoint le trousseau dès qu'il l'accepte.
        if self.keychain && self.put_in_keychain(url, &grant) {
            let _ = self.remove_from_file(url);
        }
        Some(grant)
    }

    fn put_in_keychain(&self, url: &str, grant: &Grant) -> bool {
        let Ok(json) = serde_json::to_string(grant) else { return false };
        keychain_entry(url).is_some_and(|e| e.set_password(&json).is_ok())
    }

    fn put(&self, url: &str, grant: Grant) -> Result<()> {
        if self.keychain && self.put_in_keychain(url, &grant) {
            return self.remove_from_file(url);
        }
        let mut all = self.read_file();
        all.insert(url.to_string(), grant);
        self.write_file(&all)
    }

    pub fn has(&self, url: &str) -> bool {
        self.get(url).is_some()
    }

    /// Oublie la connexion à un serveur.
    pub fn remove(&self, url: &str) -> Result<()> {
        if self.keychain
            && let Some(entry) = keychain_entry(url)
        {
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => {}
                Err(e) => bail!("impossible de retirer la connexion du trousseau : {e}"),
            }
        }
        self.remove_from_file(url)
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
            "client_name": "Willy",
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
            "<!doctype html><meta charset=\"utf-8\"><title>Willy</title>\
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Écrit dans le vrai trousseau du système, puis nettoie : `cargo test keychain -- --ignored`.
    #[test]
    #[ignore]
    fn keychain_keeps_a_grant_and_takes_over_the_old_file() {
        let path = std::env::temp_dir().join(format!("willy-auth-{}.json", uuid::Uuid::new_v4()));
        let url = format!("https://test.invalid/{}", uuid::Uuid::new_v4());
        let grant = Grant { client_id: "client".into(), token_endpoint: "https://test.invalid/token".into(), access_token: "jeton".into(), ..Default::default() };
        // Une connexion laissée dans le fichier par une version sans trousseau…
        AuthStore::at(path.clone()).put(&url, grant.clone()).unwrap();
        assert!(path.exists());
        // … passe dans le trousseau à la première lecture, et le fichier disparaît.
        let store = AuthStore { keychain: true, ..AuthStore::at(path.clone()) };
        assert_eq!(store.get(&url), Some(grant.clone()));
        assert!(!path.exists(), "le jeton est resté dans le fichier");
        assert_eq!(store.get(&url), Some(grant));
        store.remove(&url).unwrap();
        assert_eq!(store.get(&url), None);
    }
}
