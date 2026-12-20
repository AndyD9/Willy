//! Connexion à un serveur MCP : JSON-RPC sur stdio ou en HTTP.

use super::*;
use crate::images::Picture;

/// Ce qu'un outil a renvoyé : le texte pour le modèle, et ses images (pour le fil, et pour un modèle qui les lit).
#[derive(Debug)]
pub struct Reply {
    pub text: String,
    pub pictures: Vec<Picture>,
}

pub(super) enum Transport {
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
        /// Connexions OAuth : le jeton du serveur y est lu à chaque requête.
        auth: Arc<AuthStore>,
    },
}

pub struct Client {
    transport: Transport,
    next_id: AtomicU64,
    log: Arc<Mutex<VecDeque<String>>>,
}

pub(super) fn push_log(log: &Mutex<VecDeque<String>>, line: String) {
    let mut l = log.lock().unwrap();
    if l.len() >= LOG_LINES {
        l.pop_front();
    }
    l.push_back(line);
}

pub(super) fn rpc_result(v: &Value) -> Result<Value, String> {
    if let Some(e) = v.get("error") {
        return Err(e["message"].as_str().map(String::from).unwrap_or_else(|| e.to_string()));
    }
    Ok(v.get("result").cloned().unwrap_or(Value::Null))
}

/// Réponse aux requêtes que le serveur adresse au client.
pub(super) fn answer_server_request(msg: &Value, root: &Path) -> Value {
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
pub(super) fn launcher(command: &str) -> Command {
    #[cfg(windows)]
    {
        // cmd /C trouve aussi les scripts .cmd (npx.cmd, uvx…), sans fenêtre de console.
        crate::agents::refresh_path();
        let mut c = Command::new("cmd.exe");
        c.arg("/C").arg(command);
        c.creation_flags(crate::tools::CREATE_NO_WINDOW);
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
    pub(super) async fn spawn(cfg: &ServerConfig, root: &Path, log: Arc<Mutex<VecDeque<String>>>, auth: Arc<AuthStore>) -> Result<Client> {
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
                            if let Some(id) = msg["id"].as_u64()
                                && let Some(tx) = pending.lock().unwrap().remove(&id) {
                                    let _ = tx.send(rpc_result(&msg));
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
            ServerConfig::Http { url, headers, .. } => Transport::Http {
                http: reqwest::Client::new(),
                url: url.clone(),
                headers: headers.clone(),
                session: Mutex::new(None),
                auth,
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

    pub(super) async fn initialize(&self) -> Result<()> {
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

    pub(super) async fn notify(&self, method: &str, params: Value) -> Result<()> {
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

    pub(super) async fn request(&self, method: &str, params: Value) -> Result<Value> {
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

    /// POST d'un message ; la réponse peut être du JSON ou un flux SSE. Sans en-tête
    /// `Authorization` dans la configuration, le jeton de la connexion OAuth est envoyé, et
    /// renouvelé une fois si le serveur le refuse.
    pub(super) async fn http_post(&self, msg: &Value, id: Option<u64>) -> Result<Option<Value>> {
        let Transport::Http { http, url, headers, session, auth } = &self.transport else { unreachable!() };
        let own_header = headers.keys().any(|k| k.eq_ignore_ascii_case("authorization"));
        let mut retried = false;
        let resp = loop {
            let mut req = http
                .post(url)
                .header("Accept", "application/json, text/event-stream")
                .header("MCP-Protocol-Version", PROTOCOL)
                .json(msg)
                .timeout(CALL_TIMEOUT);
            for (k, v) in headers {
                req = req.header(k, v);
            }
            let token = if own_header { None } else { auth.bearer(http, url, retried).await };
            if let Some(t) = &token {
                req = req.bearer_auth(t);
            }
            if let Some(s) = session.lock().unwrap().clone() {
                req = req.header("Mcp-Session-Id", s);
            }
            let resp = req.send().await.map_err(|e| if e.is_connect() { anyhow!("aucun serveur ne répond à {url}") } else { e.into() })?;
            if resp.status() != reqwest::StatusCode::UNAUTHORIZED {
                break resp;
            }
            if own_header {
                bail!("authentification refusée (401) : vérifie l'en-tête Authorization dans la configuration");
            }
            if token.is_some() && !retried {
                retried = true;
                continue;
            }
            let www_authenticate = resp.headers().get("www-authenticate").and_then(|v| v.to_str().ok()).map(String::from);
            return Err(AuthRequired { www_authenticate }.into());
        };
        if let Some(s) = resp.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()) {
            *session.lock().unwrap() = Some(s.to_string());
        }
        let status = resp.status();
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

    pub async fn call(&self, tool: &str, args: &Value) -> Result<Reply> {
        let r = self.request("tools/call", json!({"name": tool, "arguments": args})).await?;
        let mut text = String::new();
        let mut pictures = Vec::new();
        for item in r["content"].as_array().into_iter().flatten() {
            if !text.is_empty() {
                text.push('\n');
            }
            match item["type"].as_str().unwrap_or("") {
                "text" => text.push_str(item["text"].as_str().unwrap_or("")),
                "image" => {
                    let mime = item["mimeType"].as_str().unwrap_or("");
                    text.push_str(&format!("[image {mime}]"));
                    if pictures.len() < crate::images::MAX_PER_RESULT {
                        pictures.extend(Picture::new(mime, item["data"].as_str().unwrap_or("")));
                    }
                }
                "audio" => text.push_str("[audio]"),
                "resource" => text.push_str(item["resource"]["text"].as_str().unwrap_or("[ressource]")),
                "resource_link" => text.push_str(&format!("[lien : {}]", item["uri"].as_str().unwrap_or(""))),
                _ => text.push_str(&item.to_string()),
            }
        }
        if text.is_empty()
            && let Some(s) = r.get("structuredContent") {
                text = s.to_string();
            }
        if r["isError"].as_bool() == Some(true) {
            bail!("{}", if text.is_empty() { "l'outil a échoué".into() } else { text });
        }
        Ok(Reply { text: if text.is_empty() { "(aucun résultat)".into() } else { text }, pictures })
    }
}
