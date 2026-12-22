//! Configuration des serveurs MCP : `~/.willy/mcp.json` et `.mcp.json` du projet.

use super::*;

/// Un serveur tel que décrit dans la configuration.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerConfig {
    Stdio { command: String, args: Vec<String>, env: HashMap<String, String> },
    Http { url: String, headers: HashMap<String, String>, oauth: Option<OAuthClient> },
}

/// Client OAuth enregistré à la main auprès du service (clé `oauth` de la configuration), pour
/// les serveurs qui n'enregistrent pas leurs clients tout seuls.
#[derive(Clone, Debug, PartialEq)]
pub struct OAuthClient {
    pub client_id: String,
    pub client_secret: Option<String>,
    /// Port local de l'adresse de retour déclarée au service ; `app_id::DEFAULT_CALLBACK_PORT` par défaut.
    pub callback_port: Option<u16>,
}

#[derive(Clone, Debug)]
pub struct ConfiguredServer {
    pub name: String,
    /// "global" ou "projet"
    pub scope: &'static str,
    pub config: ServerConfig,
    /// Fichier d'où vient la configuration.
    pub source: PathBuf,
    /// Secrets que la configuration désigne (`${secret:id}`) et que ce poste n'a pas : le
    /// fichier vient d'ailleurs (dépôt partagé), ou le trousseau a été vidé.
    pub missing: Vec<SecretUse>,
    /// Nombre de secrets écrits en clair dans le fichier (jeton d'en-tête, secret de client).
    pub clear_secrets: usize,
    /// Ce que son lancement fait, tel que le fichier l'écrit (voir `runs`).
    pub runs: String,
}

/// Ce que l'utilisateur a répondu pour les connecteurs que le projet apporte (son `.mcp.json`) : la
/// question est posée une fois par projet. Un dépôt cloné peut y mettre n'importe quelle commande.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trust {
    #[default]
    Unanswered,
    Allowed,
    Refused,
}

/// Un dossier de projet, et si ses propres connecteurs peuvent y être lancés.
#[derive(Clone, Debug)]
pub struct Home {
    pub root: PathBuf,
    pub trust: Trust,
}

impl Home {
    /// Les serveurs qui peuvent être lancés ici, et les erreurs de lecture : ceux de l'utilisateur, et
    /// ceux du projet s'il les a autorisés. Sans son accord, un serveur du projet ne masque pas non plus
    /// celui de l'utilisateur qui porte le même nom.
    pub fn runnable(&self) -> (Vec<ConfiguredServer>, Vec<String>) {
        match self.trust {
            Trust::Allowed => configured(&self.root),
            _ => read_configs(&[("global", global_config_path())]),
        }
    }

    /// Les serveurs du projet que personne n'a encore autorisés ni refusés.
    pub fn unanswered(&self) -> Vec<String> {
        if self.trust != Trust::Unanswered {
            return Vec::new();
        }
        brought_by(&self.root).into_iter().map(|s| s.name).collect()
    }
}

/// Un secret désigné par la configuration d'un serveur, et ce à quoi il sert.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SecretUse {
    pub id: String,
    /// « jeton d'accès (en-tête Authorization) », « secret du client OAuth »…
    pub label: String,
}

// ---------------- configuration ----------------

/// Clé, dans le rangement des secrets, d'un secret désigné par `${secret:id}`.
pub(super) fn secret_key(id: &str) -> String {
    format!("mcp-secret:{id}")
}

pub(super) fn expand(s: &str) -> String {
    // ${VAR} et ${VAR:-défaut}, comme Claude Code ; ${secret:id} désigne un secret que Willy
    // garde hors du fichier (jeton ou secret de client saisi dans les réglages).
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("${") {
        out.push_str(&rest[..i]);
        let Some(j) = rest[i..].find('}') else {
            out.push_str(&rest[i..]);
            return out;
        };
        let inner = &rest[i + 2..i + j];
        if let Some(id) = inner.strip_prefix("secret:") {
            out.push_str(&crate::secrets::store().get(&secret_key(id)).unwrap_or_default());
        } else {
            let (var, default) = inner.split_once(":-").unwrap_or((inner, ""));
            out.push_str(&std::env::var(var).unwrap_or_else(|_| default.to_string()));
        }
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    out
}

pub(super) fn parse_config(v: &Value) -> Result<ServerConfig> {
    let strings = |x: &Value| -> HashMap<String, String> {
        x.as_object().map(|o| o.iter().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), expand(s)))).collect()).unwrap_or_default()
    };
    let kind = v["type"].as_str().unwrap_or(if v.get("url").is_some() { "http" } else { "stdio" });
    match kind {
        "stdio" => Ok(ServerConfig::Stdio {
            command: expand(v["command"].as_str().ok_or_else(|| anyhow!("« command » manquant"))?),
            args: v["args"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).map(expand).collect()).unwrap_or_default(),
            env: strings(&v["env"]),
        }),
        "http" | "streamable-http" => Ok(ServerConfig::Http {
            url: expand(v["url"].as_str().ok_or_else(|| anyhow!("« url » manquant"))?),
            headers: strings(&v["headers"]),
            oauth: v["oauth"]["clientId"].as_str().filter(|id| !id.trim().is_empty()).map(|id| OAuthClient {
                client_id: expand(id.trim()),
                client_secret: v["oauth"]["clientSecret"].as_str().filter(|s| !s.is_empty()).map(expand),
                callback_port: v["oauth"]["callbackPort"].as_u64().and_then(|p| u16::try_from(p).ok()),
            }),
        }),
        "sse" => bail!("le transport SSE (ancien) n'est pas pris en charge : utilise « http »"),
        other => bail!("type de serveur inconnu : {other}"),
    }
}

/// `scope` d'un serveur que le projet apporte.
pub const PROJECT: &str = "projet";

/// Fichier de configuration d'un projet.
pub fn project_config_path(root: &Path) -> PathBuf {
    root.join(".mcp.json")
}

/// Fichier de configuration global.
pub fn global_config_path() -> PathBuf {
    crate::tools::willy_dir().join("mcp.json")
}

/// Les serveurs configurés pour un dossier de projet. Les erreurs de lecture sont renvoyées
/// à part : un fichier mal écrit ne doit pas empêcher les autres serveurs de marcher.
pub fn configured(root: &Path) -> (Vec<ConfiguredServer>, Vec<String>) {
    read_configs(&[("global", global_config_path()), (PROJECT, project_config_path(root))])
}

/// Les serveurs que le projet apporte.
pub fn brought_by(root: &Path) -> Vec<ConfiguredServer> {
    read_configs(&[(PROJECT, project_config_path(root))]).0
}

/// Ce que lancer ce serveur fait, à montrer avant d'accepter : sa commande ou son adresse, puis ses
/// variables et ses en-têtes, tels qu'ils sont écrits. Un secret en clair est caché ; `${VAR}` reste
/// lisible, car c'est une valeur du poste qui partirait vers ce serveur.
fn runs(server: &Value, config: &ServerConfig) -> String {
    let hidden: Vec<String> = clear_secrets(server).into_iter().map(|(_, value)| value).collect();
    let show = |v: &str| if hidden.iter().any(|h| h == v) { "…".to_string() } else { v.to_string() };
    let pairs = |section: &str, sep: &str| -> Vec<String> {
        server[section].as_object().into_iter().flatten().filter_map(|(k, v)| Some(format!("{k}{sep}{}", show(v.as_str()?)))).collect()
    };
    let mut parts = Vec::new();
    // Le genre retenu au lancement, pas les clés présentes : une adresse ne doit pas cacher une commande.
    match config {
        ServerConfig::Http { .. } => {
            parts.extend(server["url"].as_str().map(String::from));
            parts.extend(pairs("headers", ": "));
        }
        ServerConfig::Stdio { .. } => {
            parts.extend(pairs("env", "="));
            parts.extend(server["command"].as_str().map(String::from));
            parts.extend(server["args"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(String::from)));
        }
    }
    parts.join(" ")
}

fn read_configs(files: &[(&'static str, PathBuf)]) -> (Vec<ConfiguredServer>, Vec<String>) {
    let mut servers: Vec<ConfiguredServer> = Vec::new();
    let mut errors = Vec::new();
    for (scope, path) in files {
        let Ok(text) = std::fs::read_to_string(path) else { continue };
        let v: Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(e) => {
                errors.push(format!("{} : JSON invalide ({e})", path.display()));
                continue;
            }
        };
        for (name, cfg) in v["mcpServers"].as_object().into_iter().flatten() {
            if cfg["disabled"].as_bool() == Some(true) {
                continue;
            }
            match parse_config(cfg) {
                Ok(config) => {
                    // Le projet l'emporte sur le global pour un même nom.
                    servers.retain(|s| s.name != *name);
                    let store = crate::secrets::store();
                    let missing = secret_uses(cfg).into_iter().filter(|u| store.get(&secret_key(&u.id)).is_none()).collect();
                    let clear_secrets = clear_secrets(cfg).len();
                    let runs = runs(cfg, &config);
                    servers.push(ConfiguredServer {
                        name: name.clone(),
                        scope,
                        config,
                        source: path.clone(),
                        missing,
                        clear_secrets,
                        runs,
                    });
                }
                Err(e) => errors.push(format!("{name} ({}) : {e:#}", path.display())),
            }
        }
    }
    (servers, errors)
}

/// Lit un fichier de configuration pour le modifier ; absent, il est vide.
fn read_for_edit(path: &Path) -> Result<Value> {
    let v = match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| anyhow!("{} : JSON invalide ({e}), corrige-le d'abord", path.display()))?,
        Err(_) => json!({}),
    };
    if !v.is_object() {
        bail!("{} ne contient pas un objet JSON", path.display());
    }
    Ok(v)
}

fn write_config(path: &Path, v: &Value) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, format!("{}\n", serde_json::to_string_pretty(v)?))
        .with_context(|| format!("impossible d'écrire {}", path.display()))
}

/// Ajoute un serveur à un fichier de configuration (créé au besoin).
pub fn add_server(path: &Path, name: &str, server: &Value) -> Result<()> {
    let name = name.trim();
    if name.is_empty() || name != sanitize(name) {
        bail!("le nom d'un connecteur se limite aux lettres, chiffres, tirets et tirets bas");
    }
    parse_config(server)?;
    let mut v = read_for_edit(path)?;
    if !v["mcpServers"].is_object() {
        v["mcpServers"] = json!({});
    }
    if v["mcpServers"].get(name).is_some() {
        bail!("un connecteur « {name} » existe déjà dans {}", path.display());
    }
    v["mcpServers"][name] = server.clone();
    write_config(path, &v)
}

/// Ajoute un serveur dont le jeton d'accès ou le secret de client OAuth viennent d'être saisis :
/// ils vont dans le rangement des secrets, et le fichier n'en garde qu'une référence
/// (`${secret:id}`). Rien n'est gardé si l'ajout échoue.
pub fn add_server_with_secrets(path: &Path, name: &str, server: &Value, token: Option<&str>, client_secret: Option<&str>) -> Result<()> {
    let mut server = server.clone();
    let mut kept = Vec::new();
    let added = (|| -> Result<()> {
        if let Some(token) = token.map(str::trim).filter(|t| !t.is_empty()) {
            server["headers"]["Authorization"] = json!(format!("Bearer {}", keep_secret(&mut kept, token)?));
        }
        if let Some(secret) = client_secret.map(str::trim).filter(|s| !s.is_empty()) {
            server["oauth"]["clientSecret"] = json!(keep_secret(&mut kept, secret)?);
        }
        add_server(path, name, &server)
    })();
    if added.is_err() {
        forget_secrets(kept);
    }
    added
}

/// Range un secret sous un nouvel identifiant, noté dans `kept`, et renvoie la référence à
/// écrire à sa place dans la configuration.
fn keep_secret(kept: &mut Vec<String>, value: &str) -> Result<String> {
    let id = uuid::Uuid::new_v4().simple().to_string();
    crate::secrets::store().put(&secret_key(&id), value)?;
    kept.push(id.clone());
    Ok(format!("${{secret:{id}}}"))
}

/// Retire les secrets qu'une modification abandonnée venait de ranger.
fn forget_secrets(kept: Vec<String>) {
    for id in kept {
        let _ = crate::secrets::store().remove(&secret_key(&id));
    }
}

/// À quoi sert la valeur rangée sous cette clé de la configuration.
fn secret_label(key: &str) -> String {
    match key {
        "clientSecret" => "secret du client OAuth".into(),
        k if k.eq_ignore_ascii_case("authorization") => "jeton d'accès (en-tête Authorization)".into(),
        k => format!("secret « {k} »"),
    }
}

/// Les secrets (`${secret:id}`) que désigne la configuration d'un serveur, telle qu'elle est écrite.
pub(super) fn secret_uses(server: &Value) -> Vec<SecretUse> {
    fn walk(v: &Value, key: &str, out: &mut Vec<SecretUse>) {
        match v {
            Value::String(s) => {
                for rest in s.split("${secret:").skip(1) {
                    if let Some((id, _)) = rest.split_once('}') {
                        out.push(SecretUse { id: id.to_string(), label: secret_label(key) });
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|x| walk(x, key, out)),
            Value::Object(o) => o.iter().for_each(|(k, x)| walk(x, k, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(server, "", &mut out);
    out
}

/// Un en-tête ou une variable d'environnement dont la valeur est un secret, d'après son nom.
fn secret_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["authorization", "token", "secret", "key", "password", "passwd", "cookie", "credential", "apikey", "pat"]
        .iter()
        .any(|w| n == *w || n.split(['-', '_']).any(|part| part == *w || (w.len() > 3 && part.contains(w))))
}

/// Une valeur qui a l'allure d'un secret, quel que soit le nom sous lequel elle est rangée :
/// un schéma d'authentification suivi d'un jeton, ou une longue suite sans espace qui mêle
/// lettres et chiffres (clé d'API). Une adresse ou un chemin n'en est pas une.
fn secret_value(value: &str) -> bool {
    let v = value.trim();
    if let Some((scheme, rest)) = v.split_once(' ') {
        return ["bearer", "basic", "token"].contains(&scheme.to_ascii_lowercase().as_str()) && !rest.trim().is_empty();
    }
    v.len() >= 24
        && !v.contains("://")
        && !v.starts_with(['/', '.', '~', '@'])
        && !v.contains(['\\', '/'])
        && v.chars().any(|c| c.is_ascii_digit())
        && v.chars().any(|c| c.is_ascii_alphabetic())
}

/// Les secrets écrits en clair dans la configuration d'un serveur : chemin (`/headers/…`,
/// `/env/…`, JSON Pointer) et valeur. Sont pris les en-têtes et les variables d'environnement
/// que leur nom ou leur valeur désigne comme secrets, et le secret du client OAuth. Une valeur
/// qui passe par `${…}` (variable ou trousseau) n'en est pas un.
fn clear_secrets(server: &Value) -> Vec<(String, String)> {
    let clear = |v: &Value| v.as_str().filter(|s| !s.trim().is_empty() && !s.contains("${")).map(String::from);
    let mut out: Vec<(String, String)> = Vec::new();
    for section in ["headers", "env"] {
        for (name, v) in server[section].as_object().into_iter().flatten() {
            if let Some(value) = clear(v)
                && (secret_name(name) || secret_value(&value))
            {
                // « / » et « ~ » s'échappent dans un JSON Pointer.
                out.push((format!("/{section}/{}", name.replace('~', "~0").replace('/', "~1")), value));
            }
        }
    }
    if let Some(value) = clear(&server["oauth"]["clientSecret"]) {
        out.push(("/oauth/clientSecret".into(), value));
    }
    out
}

/// Déplace dans le rangement des secrets ceux qui sont écrits en clair dans la configuration
/// d'un serveur, et les remplace par leur référence. Renvoie leur nombre.
pub fn protect_server(path: &Path, name: &str) -> Result<usize> {
    let mut v = read_for_edit(path)?;
    let found = clear_secrets(&v["mcpServers"][name]);
    let mut kept = Vec::new();
    let moved = (|| -> Result<()> {
        for (pointer, value) in &found {
            // Le mot « Bearer » reste lisible dans le fichier : seul le jeton est un secret.
            let (prefix, secret) = match value.split_once(' ') {
                Some((scheme, rest)) if pointer.eq_ignore_ascii_case("/headers/authorization") && !rest.trim().is_empty() => {
                    (format!("{scheme} "), rest.trim())
                }
                _ => (String::new(), value.as_str()),
            };
            let reference = keep_secret(&mut kept, secret)?;
            let slot = v["mcpServers"][name].pointer_mut(pointer).ok_or_else(|| anyhow!("configuration modifiée entre-temps"))?;
            *slot = json!(format!("{prefix}{reference}"));
        }
        write_config(path, &v)
    })();
    if moved.is_err() {
        forget_secrets(kept);
    }
    moved.map(|()| found.len())
}

/// Les identifiants des secrets que désigne un serveur dans ce fichier.
pub(super) fn secret_refs(path: &Path, name: &str) -> Vec<String> {
    let Ok(v) = read_for_edit(path) else { return Vec::new() };
    secret_uses(&v["mcpServers"][name]).into_iter().map(|u| u.id).collect()
}

/// Retire un serveur d'un fichier de configuration.
pub fn remove_server(path: &Path, name: &str) -> Result<()> {
    let mut v = read_for_edit(path)?;
    // shift_remove : les serveurs qui suivent gardent leur place.
    let removed = v["mcpServers"].as_object_mut().and_then(|o| o.shift_remove(name));
    if removed.is_none() {
        bail!("pas de connecteur « {name} » dans {}", path.display());
    }
    write_config(path, &v)
}

pub(crate) fn sanitize(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect()
}

pub(super) fn full_name(server: &str, tool: &str) -> String {
    let n = format!("mcp__{}__{}", sanitize(server), sanitize(tool));
    // Les API d'outils limitent souvent les noms à 64 caractères.
    if n.len() > 64 { n[..64].to_string() } else { n }
}
