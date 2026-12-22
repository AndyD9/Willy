//! Serveurs MCP lancés, par projet : démarrage à la demande et relance.

use super::*;

// ---------------- gestionnaire ----------------

pub(super) struct Entry {
    config: ServerConfig,
    client: Option<Arc<Client>>,
    tools: Vec<McpTool>,
    error: Option<String>,
    log: Arc<Mutex<VecDeque<String>>>,
    /// Le serveur a répondu 401 : ce qu'il a dit de son serveur d'autorisation, s'il l'a dit.
    needs_auth: Option<Option<String>>,
}

/// Les serveurs lancés, par dossier de projet et nom.
#[derive(Default)]
pub struct Manager {
    pub(super) entries: tokio::sync::Mutex<HashMap<String, Entry>>,
    /// Tenu par dossier pendant que ses serveurs démarrent : un seul démarrage à la fois pour un projet,
    /// sans faire attendre les autres.
    starts: Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>,
    auth: Arc<AuthStore>,
    /// La connexion en cours dans le navigateur, pour pouvoir l'annuler.
    login: Mutex<Option<tokio_util::sync::CancellationToken>>,
}

pub(super) fn key(root: &Path, name: &str) -> String {
    format!("{}::{name}", root.display())
}

impl Manager {
    /// Avec les connexions OAuth dans un rangement de secrets à part (tests).
    #[cfg(test)]
    pub(super) fn with_secrets(secrets: crate::secrets::SecretStore) -> Self {
        Manager { auth: Arc::new(AuthStore::in_store(Arc::new(secrets))), ..Default::default() }
    }

    /// Lance les serveurs configurés pour ce projet (s'ils ne tournent pas déjà) et renvoie
    /// leurs outils, avec les erreurs à signaler. Ceux que le projet apporte attendent l'accord de
    /// l'utilisateur (`Home::runnable`) : rien d'autre ne lance un serveur.
    pub async fn tools_for(&self, home: &Home) -> (Vec<McpTool>, Vec<String>) {
        let root = home.root.as_path();
        let start = self.starts.lock().unwrap().entry(root.to_path_buf()).or_default().clone();
        let _start = start.lock().await;
        let (servers, mut errors) = home.runnable();
        let mut entries = self.entries.lock().await;
        // Les serveurs retirés de la configuration, ou qui ne sont plus autorisés, sont arrêtés.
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
                needs_auth: None,
            });
            if let Some(first) = s.missing.first() {
                // Lancé sans son secret, le serveur répondrait 401 sans dire pourquoi.
                e.client = None;
                e.tools.clear();
                e.needs_auth = None;
                e.error = Some(format!(
                    "secret manquant sur ce poste : {}. Saisis-le dans Réglages → Connecteurs",
                    first.label
                ));
                continue;
            }
            let changed = e.config != s.config;
            let dead = e.client.as_ref().is_some_and(|c| !c.alive());
            if changed || dead || (e.client.is_none() && e.error.is_none()) {
                if dead {
                    push_log(&e.log, "relance du serveur".into());
                }
                e.config = s.config.clone();
                e.client = None;
                e.tools.clear();
                e.error = None;
                e.needs_auth = None;
                starting.push((k, s.clone(), e.log.clone()));
            }
        }
        // Rien n'est tenu pendant ce temps : les serveurs déjà prêts répondent aux autres sessions.
        drop(entries);
        // Démarrage en parallèle : un serveur lent ne retarde pas les autres.
        let auth = &self.auth;
        let started = futures_util::future::join_all(starting.into_iter().map(|(k, s, log)| async move {
            let r = async {
                let client = Client::spawn(&s.config, root, log, auth.clone()).await?;
                let tools = tokio::time::timeout(START_TIMEOUT, client.list_tools())
                    .await
                    .map_err(|_| anyhow!("le serveur n'a pas donné ses outils en {} s", START_TIMEOUT.as_secs()))??;
                Ok::<_, anyhow::Error>((client, tools))
            }
            .await;
            (k, s, r)
        }))
        .await;
        let mut entries = self.entries.lock().await;
        for (k, s, r) in started {
            // Retiré ou reconnecté pendant qu'il démarrait : il repartira de zéro au prochain tour.
            let Some(e) = entries.get_mut(&k).filter(|e| e.config == s.config) else { continue };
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
                    e.needs_auth = err.downcast_ref::<AuthRequired>().map(|a| a.www_authenticate.clone());
                    push_log(&e.log, format!("erreur : {err:#}"));
                    e.error = Some(format!("{err:#}"));
                }
            }
        }
        let mut tools = Vec::new();
        for s in &servers {
            let Some(e) = entries.get(&key(root, &s.name)) else { continue };
            if let Some(err) = &e.error {
                errors.push(format!("{} : {err}", s.name));
            }
            tools.extend(e.tools.iter().cloned());
        }
        (tools, errors)
    }

    /// Appelle un outil ; relance le serveur une fois s'il s'est arrêté.
    pub async fn call(&self, home: &Home, tool: &McpTool, args: &Value) -> Result<Reply> {
        for attempt in 0..2 {
            let client = {
                let entries = self.entries.lock().await;
                entries.get(&tool.key).and_then(|e| e.client.clone())
            };
            let client = match client {
                Some(c) if c.alive() => c,
                _ if attempt == 0 => {
                    self.tools_for(home).await;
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

    pub async fn status(&self, home: &Home) -> (Vec<ServerStatus>, Vec<String>) {
        let root = home.root.as_path();
        let (servers, errors) = configured(root);
        let entries = self.entries.lock().await;
        let list = servers
            .iter()
            .map(|s| {
                let waits = s.scope == PROJECT && home.trust != Trust::Allowed;
                // Sous ce nom peut tourner celui de l'utilisateur, que le projet voudrait remplacer.
                let e = entries.get(&key(root, &s.name)).filter(|_| !waits);
                let url = match &s.config {
                    ServerConfig::Http { url, .. } => Some(url),
                    ServerConfig::Stdio { .. } => None,
                };
                let state = match e {
                    _ if waits => "à autoriser",
                    _ if !s.missing.is_empty() => "secret manquant",
                    None => "arrêté",
                    Some(e) if e.needs_auth.is_some() => "à connecter",
                    Some(e) if e.error.is_some() => "erreur",
                    Some(e) if e.client.as_ref().is_some_and(|c| c.alive()) => "prêt",
                    Some(e) if e.client.is_some() => "arrêté",
                    Some(_) => "démarrage",
                };
                ServerStatus {
                    name: s.name.clone(),
                    scope: s.scope.into(),
                    source: s.source.display().to_string(),
                    runs: s.runs.clone(),
                    transport: match &s.config {
                        ServerConfig::Stdio { command, .. } => format!("stdio · {command}"),
                        ServerConfig::Http { url, .. } => format!("http · {url}"),
                    },
                    state: state.into(),
                    missing_secrets: s.missing.clone(),
                    clear_secrets: s.clear_secrets,
                    signed_in: url.is_some_and(|u| self.auth.has(u)),
                    remote: url.is_some(),
                    error: e.and_then(|e| e.error.clone()),
                    tools: e.map(|e| e.tools.iter().map(|t| t.name.clone()).collect()).unwrap_or_default(),
                    log: e.map(|e| e.log.lock().unwrap().iter().cloned().collect()).unwrap_or_default(),
                }
            })
            .collect();
        (list, errors)
    }

    /// L'adresse d'un serveur distant configuré pour ce projet, et son client OAuth s'il en déclare un.
    fn remote(root: &Path, name: &str) -> Result<(String, Option<OAuthClient>)> {
        let (servers, _) = configured(root);
        match servers.into_iter().find(|s| s.name == name).map(|s| s.config) {
            Some(ServerConfig::Http { url, oauth, .. }) => Ok((url, oauth)),
            Some(ServerConfig::Stdio { .. }) => bail!("{name} est un serveur local : il n'y a pas de connexion à ouvrir"),
            None => bail!("pas de connecteur « {name} » pour ce projet"),
        }
    }

    /// Connecte Willy à un serveur distant (OAuth) ; `open` ouvre le navigateur. Une connexion
    /// déjà en cours est abandonnée.
    pub async fn login(&self, root: &Path, name: &str, open: impl FnOnce(&str) -> Result<()>) -> Result<()> {
        let (url, client) = Self::remote(root, name)?;
        let k = key(root, name);
        let hint = self.entries.lock().await.get(&k).and_then(|e| e.needs_auth.clone()).flatten();
        let cancel = tokio_util::sync::CancellationToken::new();
        if let Some(previous) = self.login.lock().unwrap().replace(cancel.clone()) {
            previous.cancel();
        }
        auth::login(&reqwest::Client::new(), &self.auth, &url, hint.as_deref(), client.as_ref(), open, &cancel).await?;
        // Le serveur repart de zéro, avec le jeton.
        self.entries.lock().await.remove(&k);
        Ok(())
    }

    pub fn cancel_login(&self) {
        if let Some(c) = self.login.lock().unwrap().take() {
            c.cancel();
        }
    }

    /// Oublie la connexion à un serveur distant.
    pub async fn logout(&self, root: &Path, name: &str) -> Result<()> {
        self.auth.remove(&Self::remote(root, name)?.0)?;
        self.entries.lock().await.remove(&key(root, name));
        Ok(())
    }

    /// Le serveur configuré sous ce nom pour ce projet.
    fn server(root: &Path, name: &str) -> Result<ConfiguredServer> {
        let (servers, _) = configured(root);
        servers.into_iter().find(|s| s.name == name).ok_or_else(|| anyhow!("pas de connecteur « {name} » pour ce projet"))
    }

    /// Range un secret que la configuration du serveur désigne et que ce poste n'avait pas.
    pub async fn set_secret(&self, root: &Path, name: &str, id: &str, value: &str) -> Result<()> {
        let server = Self::server(root, name)?;
        if !secret_refs(&server.source, name).iter().any(|r| r == id) {
            bail!("le connecteur « {name} » ne désigne pas ce secret");
        }
        if value.trim().is_empty() {
            bail!("le secret est vide");
        }
        crate::secrets::store().put(&secret_key(id), value.trim())?;
        self.entries.lock().await.remove(&key(root, name));
        Ok(())
    }

    /// Met dans le rangement des secrets ceux que la configuration du serveur écrit en clair.
    pub async fn protect(&self, root: &Path, name: &str) -> Result<usize> {
        protect_server(&Self::server(root, name)?.source, name)
    }

    /// Retire un serveur de sa configuration, avec sa connexion s'il en avait une.
    pub async fn remove(&self, root: &Path, name: &str) -> Result<()> {
        let server = Self::server(root, name)?;
        // Les secrets que sa configuration désigne partent avec lui.
        let secrets = secret_refs(&server.source, name);
        remove_server(&server.source, name)?;
        for id in secrets {
            crate::secrets::store().remove(&secret_key(&id))?;
        }
        if let ServerConfig::Http { url, .. } = &server.config {
            self.auth.remove(url)?;
        }
        self.entries.lock().await.remove(&key(root, name));
        Ok(())
    }

    /// Arrête les serveurs d'un projet (ils seront relancés à la prochaine utilisation).
    pub async fn restart(&self, root: &Path) {
        let prefix = format!("{}::", root.display());
        self.entries.lock().await.retain(|k, _| !k.starts_with(&prefix));
    }
}
