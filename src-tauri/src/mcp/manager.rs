//! Serveurs MCP lancés, par projet : démarrage à la demande et relance.

use super::*;

// ---------------- gestionnaire ----------------

pub(super) struct Entry {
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

pub(super) fn key(root: &Path, name: &str) -> String {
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
