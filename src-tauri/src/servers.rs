//! Serveurs lancés par l'agent : un serveur de développement, ou tout programme qui ne s'arrête
//! pas de lui-même. L'outil `bash` attend la fin d'une commande puis l'arrête ; `server_start`
//! la laisse tourner à côté de la session, garde sa sortie et trouve l'adresse qu'il sert, que
//! l'interface montre au-dessus de la zone de saisie pour que l'utilisateur l'ouvre.
//!
//! Un serveur s'arrête avec `server_stop`, à la suppression de sa session et à la fermeture de
//! Willy. Si Willy est tué sans pouvoir l'arrêter, il l'est au lancement suivant
//! (`close_orphans`) : chaque serveur a une fiche dans le dossier de données, verrouillée tant que
//! le Willy qui l'a lancé tourne.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio_util::sync::CancellationToken;

mod process;
#[cfg(test)]
mod tests;

/// Serveurs en même temps dans une session.
const MAX_PER_SESSION: usize = 6;
/// Lignes de sortie gardées par serveur, et longueur d'une ligne.
const LOG_LINES: usize = 400;
const LINE_MAX: usize = 400;
/// Attente de l'adresse au lancement, par défaut et au plus (secondes).
const WAIT_DEFAULT: u64 = 60;
const WAIT_MAX: u64 = 300;
/// Laissé à un serveur pour s'arrêter proprement avant d'être tué.
const STOP_GRACE: Duration = Duration::from_secs(3);
/// Lignes de sortie rendues au modèle avec le résultat de `server_start`.
const START_TAIL: usize = 20;

/// Prévient l'interface qu'un serveur de la session a changé (lancé, adresse trouvée, arrêté).
pub type Notify = Arc<dyn Fn() + Send + Sync>;

/// Ce que les tâches de lecture et d'attente partagent avec le serveur.
#[derive(Default)]
struct Shared {
    log: Mutex<VecDeque<String>>,
    /// Première adresse de ce poste trouvée dans la sortie.
    url: Mutex<Option<String>>,
    /// Comment le processus s'est arrêté ; None tant qu'il tourne.
    exit: Mutex<Option<String>>,
}

impl Shared {
    fn push(&self, raw: &str, notify: &Notify) {
        let line = clean_line(raw);
        if line.is_empty() {
            return;
        }
        if self.url.lock().unwrap().is_none()
            && let Some(url) = find_url(&line)
        {
            *self.url.lock().unwrap() = Some(url);
            notify();
        }
        let mut log = self.log.lock().unwrap();
        log.push_back(line);
        while log.len() > LOG_LINES {
            log.pop_front();
        }
    }

    fn tail(&self, n: usize) -> String {
        let log = self.log.lock().unwrap();
        let skip = log.len().saturating_sub(n);
        let lines: Vec<&str> = log.iter().skip(skip).map(String::as_str).collect();
        if lines.is_empty() { "(aucune sortie)".into() } else { lines.join("\n") }
    }

    fn exit(&self) -> Option<String> {
        self.exit.lock().unwrap().clone()
    }
}

/// Fiche d'un serveur dans le dossier de données, pour l'arrêter si Willy est tué.
#[derive(Serialize, Deserialize)]
struct Record {
    pid: u32,
    started: String,
}

struct Server {
    name: String,
    command: String,
    pid: u32,
    /// Port annoncé par le modèle : l'adresse est alors celle-là.
    port: Option<u16>,
    shared: Arc<Shared>,
    record: PathBuf,
    /// Verrou de la fiche, tenu tant que ce Willy tourne.
    _lock: Option<std::fs::File>,
}

/// Adresse d'un serveur : celle du port annoncé par le modèle, sinon celle trouvée dans sa sortie.
fn address(port: Option<u16>, shared: &Shared) -> Option<String> {
    port.map(|p| format!("http://localhost:{p}/")).or_else(|| shared.url.lock().unwrap().clone())
}

impl Server {
    fn url(&self) -> Option<String> {
        address(self.port, &self.shared)
    }

    fn info(&self) -> ServerInfo {
        ServerInfo { name: self.name.clone(), command: self.command.clone(), url: self.url(), exit: self.shared.exit() }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Arrêté de lui-même, il a déjà été nettoyé (voir `watch_exit`) : son numéro a pu resservir.
        if self.shared.exit().is_none() {
            process::kill_tree(self.pid, true);
        }
        std::fs::remove_file(&self.record).ok();
    }
}

/// Un serveur, pour l'interface.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ServerInfo {
    pub name: String,
    pub command: String,
    pub url: Option<String>,
    /// Comment il s'est arrêté ; absent s'il tourne.
    pub exit: Option<String>,
}

/// Les serveurs lancés, par session.
#[derive(Default, Clone)]
pub struct Servers {
    open: Arc<Mutex<HashMap<String, Vec<Server>>>>,
}

fn records_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("servers")
}

/// Au lancement de Willy : arrête les serveurs qu'un Willy arrêté brutalement a laissés. Une
/// fiche verrouillée appartient à un Willy en marche : on n'y touche pas.
pub fn close_orphans(data_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(records_dir(data_dir)) else { return };
    for path in entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")) {
        let Ok(file) = std::fs::OpenOptions::new().read(true).write(true).open(&path) else { continue };
        if file.try_lock().is_err() {
            continue;
        }
        if let Ok(record) = serde_json::from_str::<Record>(&std::fs::read_to_string(&path).unwrap_or_default()) {
            process::kill_leftover(record.pid, &record.started);
        }
        std::fs::remove_file(&path).ok();
    }
}

/// Nom de serveur utilisable dans un nom de fichier : lettres, chiffres, tirets.
pub fn clean_name(name: Option<&str>) -> String {
    let name: String = name
        .unwrap_or("")
        .trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' })
        .take(40)
        .collect();
    let name = name.trim_matches('-').to_string();
    if name.is_empty() { "dev".into() } else { name }
}

/// Un nombre, même écrit entre guillemets (un petit modèle le fait).
fn number(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// Une ligne de sortie telle qu'un terminal l'afficherait : sans couleurs, et seulement ce qui
/// suit le dernier retour chariot (une barre de progression se réécrit sur la même ligne).
fn clean_line(raw: &str) -> String {
    static ANSI: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(\x07|\x1b\\)|\x1b[@-_]").unwrap());
    let text = ANSI.replace_all(raw, "");
    let shown = text.trim_end_matches(['\r', '\n']).rsplit('\r').next().unwrap_or("").trim_end();
    crate::tools::clip(shown, LINE_MAX)
}

/// Première adresse de ce poste dans une ligne, écrite pour un navigateur : `0.0.0.0` (le
/// serveur écoute partout) devient `localhost`.
pub fn find_url(line: &str) -> Option<String> {
    static URL: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)\bhttps?://(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1?\]|[a-z0-9-]+\.localhost)(?::\d{1,5})?(?:/[^\s'\x22<>)\]]*)?",
        )
        .unwrap()
    });
    let found = URL.find(line)?.as_str().trim_end_matches(['.', ',', ';', ':']);
    Some(found.replacen("0.0.0.0", "localhost", 1).replacen("[::]", "localhost", 1))
}

/// Port d'une adresse http(s).
fn url_port(url: &str) -> Option<u16> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    match authority.rsplit_once(':') {
        Some((host, port)) if !host.ends_with('[') && !port.contains(']') => port.parse().ok(),
        _ => Some(if url.starts_with("https") { 443 } else { 80 }),
    }
}

/// Quelque chose répond-il sur ce port de ce poste (IPv4 ou IPv6) ?
async fn port_open(port: u16) -> bool {
    for host in ["127.0.0.1", "[::1]"] {
        let connect = tokio::net::TcpStream::connect(format!("{host}:{port}"));
        if matches!(tokio::time::timeout(Duration::from_millis(300), connect).await, Ok(Ok(_))) {
            return true;
        }
    }
    false
}

/// Lit une sortie du serveur ligne à ligne, même si elle n'est pas en UTF-8.
fn read_output(stream: impl AsyncRead + Unpin + Send + 'static, shared: Arc<Shared>, notify: Notify) {
    tokio::spawn(async move {
        let mut reader = BufReader::new(stream);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => shared.push(&String::from_utf8_lossy(&buf), &notify),
            }
        }
    });
}

/// Attend la fin du processus lancé ; ce qu'il a laissé tourner (dans son groupe) part avec lui.
fn watch_exit(mut child: tokio::process::Child, pid: u32, shared: Arc<Shared>, notify: Notify) {
    tokio::spawn(async move {
        let status = child.wait().await;
        process::kill_tree(pid, true);
        let text = match status {
            Ok(s) => s.code().map_or_else(|| "arrêté par un signal".to_string(), |c| format!("code de sortie {c}")),
            Err(e) => format!("état inconnu ({e})"),
        };
        *shared.exit.lock().unwrap() = Some(text);
        notify();
    });
}

impl Servers {
    /// Les serveurs de la session, pour l'interface.
    pub fn list(&self, session_id: &str) -> Vec<ServerInfo> {
        self.open.lock().unwrap().get(session_id).map(|v| v.iter().map(Server::info).collect()).unwrap_or_default()
    }

    /// Retire un serveur de la session ; il s'arrête quand le dernier lien vers lui disparaît.
    fn take(&self, session_id: &str, name: &str) -> Option<Server> {
        let mut open = self.open.lock().unwrap();
        let list = open.get_mut(session_id)?;
        let at = list.iter().position(|s| s.name == name)?;
        let server = list.remove(at);
        if list.is_empty() {
            open.remove(session_id);
        }
        Some(server)
    }

    /// Lance un serveur (`server_start`) et attend qu'il serve une adresse. Un serveur du même nom
    /// est d'abord arrêté : relancer, c'est lancer sous le même nom.
    pub async fn start(
        &self,
        data_dir: &Path,
        root: &Path,
        session_id: &str,
        args: &Value,
        cancel: &CancellationToken,
        notify: Notify,
    ) -> Result<String> {
        let command = args["command"].as_str().map(str::trim).filter(|c| !c.is_empty()).ok_or_else(|| anyhow!("argument manquant : command"))?;
        let name = clean_name(args["name"].as_str());
        let port = number(&args["port"]).map(|p| u16::try_from(p).map_err(|_| anyhow!("port invalide : {p}"))).transpose()?;
        let wait = Duration::from_secs(number(&args["wait_secs"]).unwrap_or(WAIT_DEFAULT).clamp(1, WAIT_MAX));

        if let Some(old) = self.take(session_id, &name) {
            stop_gently(old).await;
        }
        if self.list(session_id).iter().filter(|s| s.exit.is_none()).count() >= MAX_PER_SESSION {
            bail!("déjà {MAX_PER_SESSION} serveurs dans cette session : arrêtes-en un avec server_stop");
        }
        if let Some(port) = port
            && port_open(port).await
        {
            bail!(
                "le port {port} est déjà pris par un autre programme : choisis-en un autre, ou arrête celui qui l'occupe \
                 s'il vient de ce projet"
            );
        }

        let mut cmd = crate::tools::shell_command(command);
        cmd.current_dir(root)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            // Ne pas ouvrir le navigateur de l'utilisateur à sa place, ni colorer la sortie.
            .env("BROWSER", "none")
            .env("NO_COLOR", "1")
            .env("FORCE_COLOR", "0");
        process::isolate(&mut cmd);
        let mut child = cmd.spawn().with_context(|| format!("impossible de lancer « {command} »"))?;
        let pid = child.id().ok_or_else(|| anyhow!("le serveur s'est arrêté au lancement"))?;

        let shared = Arc::new(Shared::default());
        if let Some(out) = child.stdout.take() {
            read_output(out, shared.clone(), notify.clone());
        }
        if let Some(err) = child.stderr.take() {
            read_output(err, shared.clone(), notify.clone());
        }
        watch_exit(child, pid, shared.clone(), notify.clone());
        let (dir, file) = (records_dir(data_dir), format!("{session_id}-{name}.json"));
        // `ps` (ou PowerShell sous Windows) donne l'heure de démarrage : hors des tâches async.
        let (record, lock) = tokio::task::spawn_blocking(move || write_record(dir, file, pid)).await.unwrap_or_default();
        let server = Server { name: name.clone(), command: command.to_string(), pid, port, shared: shared.clone(), record, _lock: lock };
        self.open.lock().unwrap().entry(session_id.to_string()).or_default().push(server);
        notify();

        let started = Instant::now();
        loop {
            if cancel.is_cancelled() {
                if let Some(server) = self.take(session_id, &name) {
                    stop_gently(server).await;
                }
                notify();
                bail!("interrompu");
            }
            if let Some(exit) = shared.exit() {
                // Gardé dans la liste : sa sortie reste lisible avec server_logs.
                bail!("le serveur « {name} » s'est arrêté ({exit}). Sa sortie :\n{}", shared.tail(START_TAIL * 2));
            }
            let url = address(port, &shared);
            if let Some(url) = &url
                && let Some(p) = url_port(url)
                && port_open(p).await
            {
                return Ok(format!(
                    "Server \"{name}\" is running at {url}\nThe user can open it from the bar above their message box; give them \
                     this address. It keeps running after your turn: stop it with server_stop when it is no longer needed.\n\
                     Recent output:\n{}",
                    shared.tail(START_TAIL)
                ));
            }
            if started.elapsed() >= wait {
                let hint = match &url {
                    Some(url) => format!("It announced {url} but nothing answers there yet."),
                    None => "No local address found in its output yet; if you know its port, restart it with port.".into(),
                };
                return Ok(format!(
                    "Server \"{name}\" is still starting after {} s and keeps running. {hint} Check later with server_logs.\n\
                     Recent output:\n{}",
                    wait.as_secs(),
                    shared.tail(START_TAIL)
                ));
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// Arrête un serveur de la session (`server_stop`).
    pub async fn stop(&self, session_id: &str, name: &str, notify: &Notify) -> Result<String> {
        let name = clean_name(Some(name));
        let Some(server) = self.take(session_id, &name) else {
            let open = self.open.lock().unwrap();
            return Err(unknown(open.get(session_id).map(Vec::as_slice).unwrap_or_default(), &name));
        };
        let exit = server.shared.exit();
        stop_gently(server).await;
        notify();
        Ok(match exit {
            Some(exit) => format!("Server \"{name}\" had already stopped ({exit}); removed from the list."),
            None => format!("Server \"{name}\" stopped."),
        })
    }

    /// Sortie récente d'un serveur, ou la liste des serveurs de la session (`server_logs`).
    pub fn logs(&self, session_id: &str, args: &Value) -> Result<String> {
        let lines = number(&args["lines"]).unwrap_or(60).clamp(1, LOG_LINES as u64) as usize;
        let wanted = args["name"].as_str().filter(|n| !n.trim().is_empty()).map(|n| clean_name(Some(n)));
        let open = self.open.lock().unwrap();
        let list = open.get(session_id).map(Vec::as_slice).unwrap_or_default();
        match wanted {
            None if list.is_empty() => Ok("No server in this session. Start one with server_start.".into()),
            None => Ok(list.iter().map(|s| describe(&s.info())).collect::<Vec<_>>().join("\n")),
            Some(name) => match list.iter().find(|s| s.name == name) {
                Some(server) => Ok(format!("{}\n{}", describe(&server.info()), server.shared.tail(lines))),
                None => Err(unknown(list, &name)),
            },
        }
    }

    /// Arrête les serveurs de la session (supprimée).
    pub fn forget(&self, session_id: &str) {
        let gone = self.open.lock().unwrap().remove(session_id);
        drop(gone);
    }

    /// Arrête tous les serveurs (fermeture de l'app, fin de `willy run`).
    pub fn close_all(&self) {
        let gone = std::mem::take(&mut *self.open.lock().unwrap());
        drop(gone);
    }
}

/// Le serveur demandé n'existe pas : dire lesquels existent.
fn unknown(list: &[Server], name: &str) -> anyhow::Error {
    if list.is_empty() {
        return anyhow!("aucun serveur « {name} » : cette session n'en a lancé aucun");
    }
    let names: Vec<&str> = list.iter().map(|s| s.name.as_str()).collect();
    anyhow!("aucun serveur « {name} ». Serveurs de la session : {}", names.join(", "))
}

/// Une ligne par serveur : nom, état, adresse, commande.
fn describe(s: &ServerInfo) -> String {
    let state = s.exit.as_ref().map_or("running".to_string(), |e| format!("stopped ({e})"));
    let url = s.url.as_deref().unwrap_or("no address yet");
    format!("- {} · {state} · {url} · $ {}", s.name, s.command)
}

/// Demande au serveur de s'arrêter, et le tue s'il traîne.
async fn stop_gently(server: Server) {
    if server.shared.exit().is_none() {
        process::kill_tree(server.pid, false);
        let asked = Instant::now();
        while server.shared.exit().is_none() && asked.elapsed() < STOP_GRACE {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    drop(server);
}

/// Écrit et verrouille la fiche du serveur. Sans fiche, le serveur tourne quand même : il ne
/// sera simplement pas retrouvé si Willy est tué.
fn write_record(dir: PathBuf, file: String, pid: u32) -> (PathBuf, Option<std::fs::File>) {
    use std::io::Write as _;
    let path = dir.join(file);
    let Some(started) = process::started_at(pid) else { return (path, None) };
    let record = json!({ "pid": pid, "started": started }).to_string();
    let file = std::fs::create_dir_all(&dir).and_then(|_| {
        let mut file = std::fs::OpenOptions::new().create(true).truncate(true).write(true).open(&path)?;
        file.try_lock().map_err(std::io::Error::other)?;
        file.write_all(record.as_bytes())?;
        Ok(file)
    });
    (path, file.ok())
}

pub fn is_tool(name: &str) -> bool {
    matches!(name, "server_start" | "server_stop" | "server_logs")
}

/// Définition des outils de serveur.
pub fn specs() -> Vec<Value> {
    use crate::tools::spec;
    vec![
        spec(
            "server_start",
            "Start a dev server or any other long-running command (npm run dev, python -m http.server, cargo run of a web app...) \
             in the project folder. It keeps running after your turn, its output is kept, and Willy waits until it serves a \
             local address, which the user can open. Returns that address. Starting with the name of an existing server \
             restarts it. Never use bash for this: bash waits for the command to end, then kills it.",
            json!({"type": "object", "properties": {
                "command": {"type": "string", "description": "Shell command that starts the server"},
                "name": {"type": "string", "description": "Short name to refer to it later, default 'dev'"},
                "port": {"type": "integer", "description": "Port it listens on, if you know it. Otherwise Willy reads the address from its output."},
                "wait_secs": {"type": "integer", "description": "How long to wait for the address, default 60, max 300"}
            }, "required": ["command"]}),
        ),
        spec(
            "server_stop",
            "Stop a server started with server_start.",
            json!({"type": "object", "properties": {
                "name": {"type": "string"}
            }, "required": ["name"]}),
        ),
        spec(
            "server_logs",
            "Read the recent output of a server started with server_start (errors, requests). Without name, lists this \
             session's servers with their state and address.",
            json!({"type": "object", "properties": {
                "name": {"type": "string"},
                "lines": {"type": "integer", "description": "Number of last lines, default 60"}
            }}),
        ),
    ]
}
