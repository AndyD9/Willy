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
    /// Port local de l'adresse de retour déclarée au service ; 47323 par défaut.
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
}

// ---------------- configuration ----------------

pub(super) fn expand(s: &str) -> String {
    // ${VAR} et ${VAR:-défaut}, comme Claude Code.
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("${") {
        out.push_str(&rest[..i]);
        let Some(j) = rest[i..].find('}') else {
            out.push_str(&rest[i..]);
            return out;
        };
        let inner = &rest[i + 2..i + j];
        let (var, default) = inner.split_once(":-").unwrap_or((inner, ""));
        out.push_str(&std::env::var(var).unwrap_or_else(|_| default.to_string()));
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

/// Fichier de configuration global.
pub fn global_config_path() -> PathBuf {
    crate::tools::willy_dir().join("mcp.json")
}

/// Les serveurs configurés pour un dossier de projet. Les erreurs de lecture sont renvoyées
/// à part : un fichier mal écrit ne doit pas empêcher les autres serveurs de marcher.
pub fn configured(root: &Path) -> (Vec<ConfiguredServer>, Vec<String>) {
    let mut servers: Vec<ConfiguredServer> = Vec::new();
    let mut errors = Vec::new();
    for (scope, path) in [("global", global_config_path()), ("projet", root.join(".mcp.json"))] {
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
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
                    servers.push(ConfiguredServer { name: name.clone(), scope, config, source: path.clone() });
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
    std::fs::write(path, format!("{}\n", serde_json::to_string_pretty(v)?)).with_context(|| format!("impossible d'écrire {}", path.display()))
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

pub(super) fn sanitize(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect()
}

pub(super) fn full_name(server: &str, tool: &str) -> String {
    let n = format!("mcp__{}__{}", sanitize(server), sanitize(tool));
    // Les API d'outils limitent souvent les noms à 64 caractères.
    if n.len() > 64 { n[..64].to_string() } else { n }
}
