//! Client MCP (Model Context Protocol) : JSON-RPC sur stdio ou HTTP (« streamable HTTP »).
//!
//! Configuration au format de Claude Code (`mcpServers`), dans `~/.willy/mcp.json` (global)
//! et `.mcp.json` à la racine du projet. Les serveurs sont lancés à la première utilisation,
//! relancés s'ils s'arrêtent, et leurs outils apparaissent sous le nom `mcp__serveur__outil`.

use anyhow::{anyhow, bail, Context as _, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::oneshot;

const PROTOCOL: &str = "2025-06-18";
/// Au-delà de ce nombre d'outils MCP, la liste est remplacée par `tool_search`.
pub const MAX_DIRECT_TOOLS: usize = 10;
const START_TIMEOUT: Duration = Duration::from_secs(30);
const CALL_TIMEOUT: Duration = Duration::from_secs(300);
const LOG_LINES: usize = 200;

/// Un serveur tel que décrit dans la configuration.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerConfig {
    Stdio { command: String, args: Vec<String>, env: HashMap<String, String> },
    Http { url: String, headers: HashMap<String, String> },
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

#[derive(Clone, Debug, Serialize)]
pub struct McpTool {
    /// Nom exposé au modèle : mcp__serveur__outil
    pub full_name: String,
    pub server: String,
    pub name: String,
    pub description: String,
    pub schema: Value,
    pub read_only: bool,
    #[serde(skip)]
    key: String,
}

impl McpTool {
    pub fn spec(&self) -> Value {
        json!({ "type": "function", "function": {
            "name": self.full_name,
            "description": format!("[MCP {}] {}", self.server, crate::tools::clip(&self.description, 1000)),
            "parameters": self.schema,
        }})
    }
}

/// État d'un serveur, pour les réglages.
#[derive(Clone, Debug, Serialize)]
pub struct ServerStatus {
    pub name: String,
    pub scope: String,
    pub source: String,
    pub transport: String,
    /// "arrêté" | "démarrage" | "prêt" | "erreur"
    pub state: String,
    pub error: Option<String>,
    pub tools: Vec<String>,
    pub log: Vec<String>,
}

// ---------------- configuration ----------------

fn expand(s: &str) -> String {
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

fn parse_config(v: &Value) -> Result<ServerConfig> {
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
        }),
        "sse" => bail!("le transport SSE (ancien) n'est pas pris en charge : utilise « http »"),
        other => bail!("type de serveur inconnu : {other}"),
    }
}

/// Fichier de configuration global.
pub fn global_config_path() -> PathBuf {
    crate::tools::home_dir().unwrap_or_default().join(".willy").join("mcp.json")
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

fn sanitize(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect()
}

fn full_name(server: &str, tool: &str) -> String {
    let n = format!("mcp__{}__{}", sanitize(server), sanitize(tool));
    // Les API d'outils limitent souvent les noms à 64 caractères.
    if n.len() > 64 { n[..64].to_string() } else { n }
}

// ---------------- transport ----------------

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

enum Transport {
    Stdio {
        stdin: Arc<tokio::sync::Mutex<ChildStdin>>,
        pending: Pending,
        alive: Arc<AtomicBool>,
        _child: Mutex<Child>,
    },
    Http {
        http: reqwest::Client,
        url: String,
        headers: HashMap<String, String>,
        session: Mutex<Option<String>>,
    },
}

pub struct Client {
    transport: Transport,
    next_id: AtomicU64,
    log: Arc<Mutex<VecDeque<String>>>,
}

fn push_log(log: &Mutex<VecDeque<String>>, line: String) {
    let mut l = log.lock().unwrap();
    if l.len() >= LOG_LINES {
        l.pop_front();
    }
    l.push_back(line);
}

fn rpc_result(v: &Value) -> Result<Value, String> {
    if let Some(e) = v.get("error") {
        return Err(e["message"].as_str().map(String::from).unwrap_or_else(|| e.to_string()));
    }
    Ok(v.get("result").cloned().unwrap_or(Value::Null))
}

/// Réponse aux requêtes que le serveur adresse au client.
fn answer_server_request(msg: &Value, root: &Path) -> Value {
    let id = msg["id"].clone();
    match msg["method"].as_str().unwrap_or("") {
        "ping" => json!({"jsonrpc": "2.0", "id": id, "result": {}}),
        "roots/list" => json!({"jsonrpc": "2.0", "id": id, "result": {"roots": [
            {"uri": format!("file://{}", root.display()), "name": root.file_name().and_then(|n| n.to_str()).unwrap_or("projet")}
        ]}}),
        m => json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("méthode non prise en charge : {m}")}}),
    }
}

/// Commande qui lance un serveur MCP en stdio.
fn launcher(command: &str) -> Command {
    #[cfg(windows)]
    {
        // cmd /C trouve aussi les scripts .cmd (npx.cmd, uvx…), sans fenêtre de console.
        let mut c = Command::new("cmd.exe");
        c.arg("/C").arg(command);
        c.creation_flags(0x0800_0000);
        c
    }
    #[cfg(not(windows))]
    {
        // Une app lancée depuis le Finder n'a pas le PATH du terminal : on passe par le shell
        // de connexion pour trouver npx, uvx, docker…
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
        let mut c = Command::new(shell);
        c.arg("-lc").arg(r#"exec "$0" "$@""#).arg(command);
        c
    }
}

impl Client {
    async fn spawn(cfg: &ServerConfig, root: &Path, log: Arc<Mutex<VecDeque<String>>>) -> Result<Client> {
        let transport = match cfg {
            ServerConfig::Stdio { command, args, env } => {
                let mut child = launcher(command)
                    .args(args)
                    .envs(env)
                    .current_dir(root)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .kill_on_drop(true)
                    .spawn()
                    .with_context(|| format!("impossible de lancer {command}"))?;
                let stdin = Arc::new(tokio::sync::Mutex::new(child.stdin.take().unwrap()));
                let stdout = child.stdout.take().unwrap();
                let stderr = child.stderr.take().unwrap();
                let pending: Pending = Arc::default();
                let alive = Arc::new(AtomicBool::new(true));
                {
                    let log = log.clone();
                    tokio::spawn(async move {
                        let mut lines = BufReader::new(stderr).lines();
                        while let Ok(Some(l)) = lines.next_line().await {
                            push_log(&log, l);
                        }
                    });
                }
                {
                    let (pending, alive, stdin, log, root) = (pending.clone(), alive.clone(), stdin.clone(), log.clone(), root.to_path_buf());
                    tokio::spawn(async move {
                        let mut lines = BufReader::new(stdout).lines();
                        while let Ok(Some(line)) = lines.next_line().await {
                            let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                                push_log(&log, format!("(sortie non JSON) {line}"));
                                continue;
                            };
                            if msg.get("method").is_some() {
                                if msg.get("id").is_some() {
                                    let reply = answer_server_request(&msg, &root);
                                    let mut w = stdin.lock().await;
                                    let _ = w.write_all(format!("{reply}\n").as_bytes()).await;
                                    let _ = w.flush().await;
                                }
                                continue; // notification : rien à faire
                            }
                            if let Some(id) = msg["id"].as_u64() {
                                if let Some(tx) = pending.lock().unwrap().remove(&id) {
                                    let _ = tx.send(rpc_result(&msg));
                                }
                            }
                        }
                        alive.store(false, Ordering::SeqCst);
                        push_log(&log, "(le serveur s'est arrêté)".into());
                        for (_, tx) in pending.lock().unwrap().drain() {
                            let _ = tx.send(Err("le serveur s'est arrêté".into()));
                        }
                    });
                }
                Transport::Stdio { stdin, pending, alive, _child: Mutex::new(child) }
            }
            ServerConfig::Http { url, headers } => Transport::Http {
                http: reqwest::Client::new(),
                url: url.clone(),
                headers: headers.clone(),
                session: Mutex::new(None),
            },
        };
        let client = Client { transport, next_id: AtomicU64::new(1), log };
        tokio::time::timeout(START_TIMEOUT, client.initialize())
            .await
            .map_err(|_| anyhow!("le serveur n'a pas répondu à l'initialisation en {} s", START_TIMEOUT.as_secs()))??;
        Ok(client)
    }

    pub fn alive(&self) -> bool {
        match &self.transport {
            Transport::Stdio { alive, .. } => alive.load(Ordering::SeqCst),
            Transport::Http { .. } => true,
        }
    }

    async fn initialize(&self) -> Result<()> {
        let r = self
            .request(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL,
                    "capabilities": {"roots": {"listChanged": false}},
                    "clientInfo": {"name": "willy", "version": env!("CARGO_PKG_VERSION")},
                }),
            )
            .await?;
        push_log(
            &self.log,
            format!(
                "connecté : {} {} (protocole {})",
                r["serverInfo"]["name"].as_str().unwrap_or("?"),
                r["serverInfo"]["version"].as_str().unwrap_or(""),
                r["protocolVersion"].as_str().unwrap_or("?")
            ),
        );
        self.notify("notifications/initialized", json!({})).await
    }

    async fn notify(&self, method: &str, params: Value) -> Result<()> {
        let msg = json!({"jsonrpc": "2.0", "method": method, "params": params});
        match &self.transport {
            Transport::Stdio { stdin, .. } => {
                let mut w = stdin.lock().await;
                w.write_all(format!("{msg}\n").as_bytes()).await?;
                w.flush().await?;
                Ok(())
            }
            Transport::Http { .. } => self.http_post(&msg, None).await.map(|_| ()),
        }
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        match &self.transport {
            Transport::Stdio { stdin, pending, alive, .. } => {
                if !alive.load(Ordering::SeqCst) {
                    bail!("le serveur s'est arrêté");
                }
                let (tx, rx) = oneshot::channel();
                pending.lock().unwrap().insert(id, tx);
                {
                    let mut w = stdin.lock().await;
                    w.write_all(format!("{msg}\n").as_bytes()).await?;
                    w.flush().await?;
                }
                match tokio::time::timeout(CALL_TIMEOUT, rx).await {
                    Ok(Ok(r)) => r.map_err(|e| anyhow!(e)),
                    Ok(Err(_)) => bail!("le serveur s'est arrêté"),
                    Err(_) => {
                        pending.lock().unwrap().remove(&id);
                        bail!("pas de réponse du serveur en {} s", CALL_TIMEOUT.as_secs())
                    }
                }
            }
            Transport::Http { .. } => {
                let v = self.http_post(&msg, Some(id)).await?.ok_or_else(|| anyhow!("réponse vide du serveur"))?;
                rpc_result(&v).map_err(|e| anyhow!(e))
            }
        }
    }

    /// POST d'un message ; la réponse peut être du JSON ou un flux SSE.
    async fn http_post(&self, msg: &Value, id: Option<u64>) -> Result<Option<Value>> {
        let Transport::Http { http, url, headers, session } = &self.transport else { unreachable!() };
        let mut req = http
            .post(url)
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", PROTOCOL)
            .json(msg)
            .timeout(CALL_TIMEOUT);
        for (k, v) in headers {
            req = req.header(k, v);
        }
        if let Some(s) = session.lock().unwrap().clone() {
            req = req.header("Mcp-Session-Id", s);
        }
        let resp = req.send().await.map_err(|e| if e.is_connect() { anyhow!("aucun serveur ne répond à {url}") } else { e.into() })?;
        if let Some(s) = resp.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()) {
            *session.lock().unwrap() = Some(s.to_string());
        }
        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED {
            bail!("authentification refusée (401) : ajoute l'en-tête Authorization dans la configuration");
        }
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            bail!("le serveur a répondu {status} : {}", crate::tools::clip(&body, 300));
        }
        let Some(id) = id else { return Ok(None) };
        let is_sse = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|c| c.contains("event-stream"));
        let text = resp.text().await?;
        if !is_sse {
            return Ok(Some(serde_json::from_str(&text)?));
        }
        for line in text.lines() {
            let Some(data) = line.strip_prefix("data:") else { continue };
            let Ok(v) = serde_json::from_str::<Value>(data.trim()) else { continue };
            if v["id"].as_u64() == Some(id) {
                return Ok(Some(v));
            }
        }
        bail!("pas de réponse dans le flux du serveur")
    }

    pub async fn list_tools(&self) -> Result<Vec<Value>> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let r = self.request("tools/list", params).await?;
            out.extend(r["tools"].as_array().cloned().unwrap_or_default());
            match r["nextCursor"].as_str() {
                Some(c) if !c.is_empty() && out.len() < 1000 => cursor = Some(c.to_string()),
                _ => break,
            }
        }
        Ok(out)
    }

    pub async fn call(&self, tool: &str, args: &Value) -> Result<String> {
        let r = self.request("tools/call", json!({"name": tool, "arguments": args})).await?;
        let mut text = String::new();
        for item in r["content"].as_array().into_iter().flatten() {
            if !text.is_empty() {
                text.push('\n');
            }
            match item["type"].as_str().unwrap_or("") {
                "text" => text.push_str(item["text"].as_str().unwrap_or("")),
                "image" => text.push_str(&format!("[image {}]", item["mimeType"].as_str().unwrap_or(""))),
                "audio" => text.push_str("[audio]"),
                "resource" => text.push_str(item["resource"]["text"].as_str().unwrap_or("[ressource]")),
                "resource_link" => text.push_str(&format!("[lien : {}]", item["uri"].as_str().unwrap_or(""))),
                _ => text.push_str(&item.to_string()),
            }
        }
        if text.is_empty() {
            if let Some(s) = r.get("structuredContent") {
                text = s.to_string();
            }
        }
        if r["isError"].as_bool() == Some(true) {
            bail!("{}", if text.is_empty() { "l'outil a échoué".into() } else { text });
        }
        Ok(if text.is_empty() { "(aucun résultat)".into() } else { text })
    }
}

// ---------------- gestionnaire ----------------

struct Entry {
    config: ServerConfig,
    client: Option<Arc<Client>>,
    tools: Vec<McpTool>,
    error: Option<String>,
    log: Arc<Mutex<VecDeque<String>>>,
    scope: &'static str,
    source: PathBuf,
}

/// Les serveurs lancés, par dossier de projet et nom.
#[derive(Default)]
pub struct Manager {
    entries: tokio::sync::Mutex<HashMap<String, Entry>>,
}

fn key(root: &Path, name: &str) -> String {
    format!("{}::{name}", root.display())
}

impl Manager {
    /// Lance les serveurs configurés pour ce projet (s'ils ne tournent pas déjà) et renvoie
    /// leurs outils, avec les erreurs à signaler.
    pub async fn tools_for(&self, root: &Path) -> (Vec<McpTool>, Vec<String>) {
        let (servers, mut errors) = configured(root);
        let mut entries = self.entries.lock().await;
        // Les serveurs retirés de la configuration sont arrêtés.
        let prefix = format!("{}::", root.display());
        let wanted: Vec<String> = servers.iter().map(|s| key(root, &s.name)).collect();
        entries.retain(|k, _| !k.starts_with(&prefix) || wanted.contains(k));

        let mut starting = Vec::new();
        for s in &servers {
            let k = key(root, &s.name);
            let e = entries.entry(k.clone()).or_insert_with(|| Entry {
                config: s.config.clone(),
                client: None,
                tools: Vec::new(),
                error: None,
                log: Arc::default(),
                scope: s.scope,
                source: s.source.clone(),
            });
            let changed = e.config != s.config;
            let dead = e.client.as_ref().is_some_and(|c| !c.alive());
            if changed || dead || (e.client.is_none() && e.error.is_none()) {
                if dead {
                    push_log(&e.log, "relance du serveur".into());
                }
                e.config = s.config.clone();
                e.client = None;
                e.error = None;
                starting.push((k, s.clone(), e.log.clone()));
            }
        }
        // Démarrage en parallèle : un serveur lent ne retarde pas les autres.
        let started = futures_util::future::join_all(starting.into_iter().map(|(k, s, log)| async move {
            let r = async {
                let client = Client::spawn(&s.config, root, log).await?;
                let tools = client.list_tools().await?;
                Ok::<_, anyhow::Error>((client, tools))
            }
            .await;
            (k, s, r)
        }))
        .await;
        for (k, s, r) in started {
            let e = entries.get_mut(&k).unwrap();
            match r {
                Ok((client, raw)) => {
                    e.tools = raw
                        .iter()
                        .filter_map(|t| {
                            let name = t["name"].as_str()?.to_string();
                            let mut schema = t["inputSchema"].clone();
                            if !schema.is_object() {
                                schema = json!({"type": "object", "properties": {}});
                            }
                            Some(McpTool {
                                full_name: full_name(&s.name, &name),
                                server: s.name.clone(),
                                description: t["description"].as_str().unwrap_or("").to_string(),
                                read_only: t["annotations"]["readOnlyHint"].as_bool() == Some(true),
                                schema,
                                name,
                                key: k.clone(),
                            })
                        })
                        .collect();
                    e.client = Some(Arc::new(client));
                }
                Err(err) => {
                    push_log(&e.log, format!("erreur : {err:#}"));
                    e.error = Some(format!("{err:#}"));
                }
            }
        }
        let mut tools = Vec::new();
        for s in &servers {
            let e = &entries[&key(root, &s.name)];
            if let Some(err) = &e.error {
                errors.push(format!("{} : {err}", s.name));
            }
            tools.extend(e.tools.iter().cloned());
        }
        (tools, errors)
    }

    /// Appelle un outil ; relance le serveur une fois s'il s'est arrêté.
    pub async fn call(&self, root: &Path, tool: &McpTool, args: &Value) -> Result<String> {
        for attempt in 0..2 {
            let client = {
                let entries = self.entries.lock().await;
                entries.get(&tool.key).and_then(|e| e.client.clone())
            };
            let client = match client {
                Some(c) if c.alive() => c,
                _ if attempt == 0 => {
                    self.tools_for(root).await;
                    continue;
                }
                _ => bail!("le serveur MCP {} n'est pas disponible", tool.server),
            };
            match client.call(&tool.name, args).await {
                Err(_) if !client.alive() && attempt == 0 => continue,
                r => return r,
            }
        }
        bail!("le serveur MCP {} s'est arrêté", tool.server)
    }

    pub async fn status(&self, root: &Path) -> (Vec<ServerStatus>, Vec<String>) {
        let (servers, errors) = configured(root);
        let entries = self.entries.lock().await;
        let list = servers
            .iter()
            .map(|s| {
                let e = entries.get(&key(root, &s.name));
                let state = match e {
                    None => "arrêté",
                    Some(e) if e.error.is_some() => "erreur",
                    Some(e) if e.client.as_ref().is_some_and(|c| c.alive()) => "prêt",
                    Some(e) if e.client.is_some() => "arrêté",
                    Some(_) => "démarrage",
                };
                ServerStatus {
                    name: s.name.clone(),
                    scope: e.map(|e| e.scope).unwrap_or(s.scope).into(),
                    source: e.map(|e| e.source.clone()).unwrap_or(s.source.clone()).display().to_string(),
                    transport: match &s.config {
                        ServerConfig::Stdio { command, .. } => format!("stdio · {command}"),
                        ServerConfig::Http { url, .. } => format!("http · {url}"),
                    },
                    state: state.into(),
                    error: e.and_then(|e| e.error.clone()),
                    tools: e.map(|e| e.tools.iter().map(|t| t.name.clone()).collect()).unwrap_or_default(),
                    log: e.map(|e| e.log.lock().unwrap().iter().cloned().collect()).unwrap_or_default(),
                }
            })
            .collect();
        (list, errors)
    }

    /// Arrête les serveurs d'un projet (ils seront relancés à la prochaine utilisation).
    pub async fn restart(&self, root: &Path) {
        let prefix = format!("{}::", root.display());
        self.entries.lock().await.retain(|k, _| !k.starts_with(&prefix));
    }
}

/// Outils proposés au modèle : tous, ou `tool_search` s'il y en a trop.
pub fn specs_for(tools: &[McpTool]) -> Vec<Value> {
    if tools.is_empty() {
        return Vec::new();
    }
    if tools.len() <= MAX_DIRECT_TOOLS {
        return tools.iter().map(McpTool::spec).collect();
    }
    let mut servers: Vec<&str> = tools.iter().map(|t| t.server.as_str()).collect();
    servers.dedup();
    vec![json!({ "type": "function", "function": {
        "name": "tool_search",
        "description": format!(
            "Find extra tools from the connected MCP servers ({}: {} tools in all). Returns the matching tools with \
             their parameters; then call them directly by their full name (mcp__server__tool).",
            servers.join(", "), tools.len()
        ),
        "parameters": {"type": "object", "properties": {
            "query": {"type": "string", "description": "What you want to do, in a few words"}
        }, "required": ["query"]},
    }})]
}

/// `tool_search` : les outils les plus proches de la requête, avec leur schéma.
pub fn search(tools: &[McpTool], query: &str) -> String {
    let words: Vec<String> = query.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 1).map(String::from).collect();
    let mut scored: Vec<(usize, &McpTool)> = tools
        .iter()
        .map(|t| {
            let hay = format!("{} {} {}", t.server, t.name, t.description).to_lowercase();
            let name = t.name.to_lowercase();
            let score = words.iter().map(|w| if name.contains(w.as_str()) { 3 } else if hay.contains(w.as_str()) { 1 } else { 0 }).sum();
            (score, t)
        })
        .filter(|(s, _)| *s > 0)
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0));
    if scored.is_empty() {
        let names: Vec<&str> = tools.iter().map(|t| t.full_name.as_str()).collect();
        return format!("Aucun outil ne correspond. Outils disponibles : {}", names.join(", "));
    }
    scored
        .iter()
        .take(5)
        .map(|(_, t)| {
            format!(
                "{}{}\n{}\nParamètres : {}",
                t.full_name,
                if t.read_only { " (lecture seule)" } else { "" },
                crate::tools::clip(&t.description, 600),
                crate::tools::clip(&t.schema.to_string(), 1500)
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    fn project_with_fake(many: bool) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("willy-mcp-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_mcp.py");
        let cfg = json!({"mcpServers": {
            "fake": {"command": "python3", "args": [script], "env": {"FAKE_MCP_MANY": if many { "1" } else { "0" }}},
            "broken": {"command": "willy-command-that-does-not-exist"},
        }});
        std::fs::write(dir.join(".mcp.json"), cfg.to_string()).unwrap();
        dir
    }

    #[tokio::test]
    async fn stdio_server_lists_calls_and_restarts() {
        let root = project_with_fake(false);
        let m = Manager::default();
        let (tools, errors) = m.tools_for(&root).await;
        let names: Vec<&str> = tools.iter().map(|t| t.full_name.as_str()).collect();
        assert_eq!(names, ["mcp__fake__echo", "mcp__fake__write_note", "mcp__fake__crash"]);
        assert!(tools[0].read_only && !tools[1].read_only);
        assert_eq!(errors.len(), 1, "le serveur cassé doit être signalé : {errors:?}");
        assert!(errors[0].starts_with("broken"));

        assert_eq!(m.call(&root, &tools[0], &json!({"text": "bonjour"})).await.unwrap(), "bonjour");
        let err = m.call(&root, &tools[1], &json!({})).await.unwrap_err().to_string();
        assert!(err.contains("missing note"), "{err}");
        // Le serveur s'arrête : l'appel échoue, puis le serveur est relancé au suivant.
        assert!(m.call(&root, &tools[2], &json!({})).await.is_err());
        assert_eq!(m.call(&root, &tools[0], &json!({"text": "encore"})).await.unwrap(), "encore");
        let (status, _) = m.status(&root).await;
        let fake = status.iter().find(|s| s.name == "fake").unwrap();
        assert_eq!(fake.state, "prêt");
        assert!(fake.log.iter().any(|l| l.contains("connecté : fake")));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn many_tools_are_replaced_by_tool_search() {
        let t = |name: &str, d: &str| McpTool {
            full_name: full_name("srv", name),
            server: "srv".into(),
            name: name.into(),
            description: d.into(),
            schema: json!({"type": "object"}),
            read_only: false,
            key: String::new(),
        };
        let mut tools: Vec<McpTool> = (0..11).map(|i| t(&format!("tool_{i}"), "Something.")).collect();
        tools.push(t("create_issue", "Create a GitHub issue."));
        let specs = specs_for(&tools);
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0]["function"]["name"], "tool_search");
        let found = search(&tools, "open an issue on github");
        assert!(found.starts_with("mcp__srv__create_issue"), "{found}");
        assert_eq!(full_name("my server", "a.b"), "mcp__my_server__a_b");
        unsafe { std::env::set_var("WILLY_TEST_TOKEN", "abc") };
        assert_eq!(expand("Bearer ${WILLY_TEST_TOKEN} ${NOPE:-x}"), "Bearer abc x");
    }

    /// Faux serveur HTTP : vérifie que l'identifiant de session est renvoyé à chaque requête.
    #[tokio::test]
    async fn http_server_keeps_its_session() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let seen: Arc<Mutex<Vec<(String, bool)>>> = Arc::default();
        let log = seen.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let log = log.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 65536];
                    let mut n = 0;
                    loop {
                        let k = sock.read(&mut buf[n..]).await.unwrap();
                        n += k;
                        let text = String::from_utf8_lossy(&buf[..n]).to_string();
                        if let Some(i) = text.find("\r\n\r\n") {
                            let len: usize = text.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap())).unwrap_or(0);
                            if n >= i + 4 + len || k == 0 {
                                break;
                            }
                        }
                    }
                    let text = String::from_utf8_lossy(&buf[..n]).to_string();
                    let has_session = text.to_lowercase().contains("mcp-session-id: s-42");
                    let body: Value = serde_json::from_str(text.split("\r\n\r\n").nth(1).unwrap()).unwrap();
                    let method = body["method"].as_str().unwrap().to_string();
                    log.lock().unwrap().push((method.clone(), has_session));
                    let reply = match method.as_str() {
                        "initialize" => Some(json!({"protocolVersion": PROTOCOL, "serverInfo": {"name": "web"}, "capabilities": {}})),
                        "tools/list" => Some(json!({"tools": [{"name": "search", "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": true}}]})),
                        "tools/call" => Some(json!({"content": [{"type": "text", "text": "résultat web"}]})),
                        _ => None,
                    };
                    let resp = match reply {
                        // Réponse en flux SSE, comme beaucoup de serveurs HTTP.
                        Some(r) => {
                            let data = json!({"jsonrpc": "2.0", "id": body["id"], "result": r});
                            let sse = format!("event: message\ndata: {data}\n\n");
                            format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nMcp-Session-Id: s-42\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{sse}", sse.len())
                        }
                        None => "HTTP/1.1 202 Accepted\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".to_string(),
                    };
                    sock.write_all(resp.as_bytes()).await.unwrap();
                });
            }
        });
        let root = std::env::temp_dir().join(format!("willy-mcp-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(".mcp.json"), json!({"mcpServers": {"web": {"type": "http", "url": url}}}).to_string()).unwrap();
        let m = Manager::default();
        let (tools, errors) = m.tools_for(&root).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(m.call(&root, &tools[0], &json!({})).await.unwrap(), "résultat web");
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen[0], ("initialize".to_string(), false));
        assert!(seen[1..].iter().all(|(_, s)| *s), "identifiant de session non renvoyé : {seen:?}");
        std::fs::remove_dir_all(&root).ok();
    }
}
