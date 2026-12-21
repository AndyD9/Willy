//! Parler à un agent CLI en JSON-RPC, une ligne par message, sur son entrée et sa sortie : ce que
//! partagent les routes ACP (`acp.rs`) et Codex (`codex.rs`).
//!
//! Le CLI met jusqu'à une dizaine de secondes à démarrer : son processus reste ouvert d'un tour à
//! l'autre (`Connections`, un par bot et par session).

use crate::agent::Ctx;
use crate::room::desk::Seat;
use crate::types::ExternalAgent;
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::future::Future;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::sync::mpsc;
use tokio::time::Instant;

/// Temps laissé au CLI pour démarrer et répondre à `initialize` (une dizaine de secondes pour
/// Gemini CLI, davantage au premier lancement).
pub const START: Duration = Duration::from_secs(120);
/// Temps laissé pour ouvrir ou recharger une conversation, et pour changer de mode.
pub const OPEN: Duration = Duration::from_secs(60);
/// Après une demande d'arrêt, temps laissé à l'agent pour conclure avant de le tuer.
pub const STOP_GRACE: Duration = Duration::from_secs(5);
/// Un agent qui n'a pas servi depuis ce temps est fermé : sa conversation se recharge au besoin.
const IDLE: Duration = Duration::from_secs(15 * 60);

/// Les agents ouverts : un processus par bot dans chaque session, gardé d'un tour à l'autre.
#[derive(Default)]
pub struct Connections(Arc<Mutex<HashMap<(String, String), Shared>>>);

pub type Shared = Arc<tokio::sync::Mutex<Connection>>;

impl Connections {
    /// L'agent déjà ouvert pour le bot du tour, s'il tourne encore et convient (`fits`) ; sinon celui
    /// que lance `open`, qui prend sa place.
    pub async fn ready(
        &self,
        ctx: &Ctx,
        agent: &ExternalAgent,
        fits: impl Fn(&Connection) -> bool,
        open: impl Future<Output = Result<Connection>>,
    ) -> Result<Shared> {
        let place = (ctx.session_id.clone(), ctx.bot.clone());
        let known = self.0.lock().unwrap().get(&place).cloned();
        if let Some(shared) = known {
            let usable = {
                let mut conn = shared.lock().await;
                // Les réglages de l'agent ont pu changer : sa commande, ou ses clés d'API.
                conn.agent == *agent && conn.alive() && fits(&conn)
            };
            if usable {
                return Ok(shared);
            }
            // Arrêté avant que le suivant ne reprenne la même conversation.
            self.close(&place.0, Some(&place.1));
        }
        let conn = tokio::select! {
            opened = open => opened?,
            _ = ctx.cancel.cancelled() => bail!("interrompu"),
        };
        let shared = Arc::new(tokio::sync::Mutex::new(conn));
        self.0.lock().unwrap().insert(place, shared.clone());
        Ok(shared)
    }

    /// Le tour est fini : l'agent reste ouvert pour le suivant, un moment.
    pub fn rest(&self, ctx: &Ctx, conn: &mut Connection) {
        conn.used = Instant::now();
        let (all, place) = (self.0.clone(), (ctx.session_id.clone(), ctx.bot.clone()));
        tokio::spawn(async move {
            tokio::time::sleep(IDLE).await;
            let mut all = all.lock().unwrap();
            // Occupé, ou servi entre-temps : la fin de ce tour-là s'en charge.
            if all.get(&place).is_some_and(|shared| shared.try_lock().is_ok_and(|conn| conn.used.elapsed() >= IDLE)) {
                all.remove(&place);
            }
        });
    }

    /// Ferme les agents de la session, ou celui d'un seul bot : leur processus s'arrête (dès la fin
    /// du tour en cours).
    pub fn close(&self, session_id: &str, bot: Option<&str>) {
        self.0.lock().unwrap().retain(|(s, b), _| s != session_id || bot.is_some_and(|bot| bot != b));
    }
}

pub struct Connection {
    /// Agent qui tourne, tel qu'il était réglé à son lancement.
    agent: ExternalAgent,
    /// Ce qu'il sait du bot pour lequel il parle (`Bot::introduction`).
    pub introduction: String,
    used: Instant,
    /// Tué quand la connexion est lâchée.
    child: Child,
    stdin: ChildStdin,
    /// Messages de l'agent, lus au fur et à mesure ; fermé quand il s'arrête.
    incoming: mpsc::UnboundedReceiver<Value>,
    errors: Arc<Mutex<Vec<u8>>>,
    next_id: u64,
    /// Id de la conversation chez l'agent.
    pub conversation: String,
    /// Modes qu'il propose, s'il en propose, et celui qu'il applique.
    pub modes: Vec<String>,
    pub mode: Option<String>,
    /// Modèles que propose le compte de l'utilisateur, et celui à demander à chaque tour (None = le sien).
    pub models: Vec<String>,
    pub model: Option<String>,
}

impl Connection {
    /// Lance l'agent dans le dossier de la session. Sa conversation reste à ouvrir. `seat` : voir
    /// `room/desk.rs`.
    pub async fn start(ctx: &Ctx, agent: &ExternalAgent, seat: Option<&Seat>) -> Result<Connection> {
        Self::launch(agent, &ctx.root, seat, ctx.settings.known_bot(&ctx.bot)?.introduction()).await
    }

    /// Lance l'agent dans `root`, hors de toute session : pour lui demander ce qu'il propose.
    pub async fn launch(agent: &ExternalAgent, root: &Path, seat: Option<&Seat>, introduction: String) -> Result<Connection> {
        let found = agent.clone();
        // Trouver le programme peut interroger le shell de connexion : hors du fil asynchrone.
        let program = tokio::task::spawn_blocking(move || super::chat_program(&found)).await??;
        let mut child = super::command(&program, root, seat).spawn().map_err(|e| anyhow!("impossible de lancer {} : {e}", agent.name))?;
        let stdin = child.stdin.take().ok_or_else(|| anyhow!("entrée du CLI indisponible"))?;
        let stdout = child.stdout.take().ok_or_else(|| anyhow!("sortie du CLI indisponible"))?;
        let (errors, _) = super::collect(child.stderr.take().ok_or_else(|| anyhow!("sortie d'erreur du CLI indisponible"))?);
        let (tx, incoming) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            // Ce qui n'est pas du JSON (un message du shell de connexion) est ignoré.
            while let Ok(Some(line)) = lines.next_line().await {
                if let Ok(message) = serde_json::from_str::<Value>(&line)
                    && tx.send(message).is_err()
                {
                    break;
                }
            }
        });
        Ok(Connection {
            agent: agent.clone(),
            introduction,
            used: Instant::now(),
            child,
            stdin,
            incoming,
            errors,
            next_id: 0,
            conversation: String::new(),
            modes: vec![],
            mode: None,
            models: vec![],
            model: None,
        })
    }

    async fn send(&mut self, message: Value) -> Result<()> {
        // Un agent mort ferme son entrée : sa sortie d'erreur dit pourquoi, pas « broken pipe ».
        let line = format!("{message}\n");
        let sent = async {
            self.stdin.write_all(line.as_bytes()).await?;
            self.stdin.flush().await
        };
        if sent.await.is_err() {
            bail!(self.stopped());
        }
        Ok(())
    }

    /// Prévient l'agent, sans attendre de réponse.
    pub async fn notify(&mut self, method: &str, params: Value) -> Result<()> {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params })).await
    }

    /// Envoie une demande ; renvoie son id, à attendre dans la boucle du tour (`response_to`).
    pub async fn call(&mut self, method: &str, params: Value) -> Result<u64> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).await?;
        Ok(id)
    }

    /// Envoie une demande hors d'un tour et attend sa réponse : les notifications sont ignorées (une
    /// conversation rechargée est rejouée ainsi) et les demandes de l'agent refusées.
    pub async fn ask(&mut self, method: &str, params: Value, within: Duration) -> Result<Value> {
        let id = self.call(method, params).await?;
        let waiting = async {
            loop {
                let Some(message) = self.incoming.recv().await else { bail!(self.stopped()) };
                if let Some(result) = response_to(&message, id) {
                    return result;
                }
                self.refuse(&message).await?;
            }
        };
        let answered = tokio::time::timeout(within, waiting).await;
        answered.map_err(|_| anyhow!("{} ne répond pas.", self.agent.name))?
    }

    /// Répond à une demande de l'agent.
    pub async fn reply(&mut self, message: &Value, result: Value) -> Result<()> {
        self.send(json!({ "jsonrpc": "2.0", "id": message["id"], "result": result })).await
    }

    /// Répond « pas pris en charge » à une demande de l'agent, pour qu'il n'attende pas.
    pub async fn refuse(&mut self, message: &Value) -> Result<()> {
        if message["method"].is_string() && !message["id"].is_null() {
            let error = json!({ "code": -32601, "message": "not supported by Willy" });
            self.send(json!({ "jsonrpc": "2.0", "id": message["id"], "error": error })).await?;
        }
        Ok(())
    }

    /// Le prochain message pendant un tour. None, une seule fois, quand l'utilisateur arrête le tour :
    /// à dire à l'agent, qui a alors jusqu'à `stop_by` pour conclure. Passé ce délai il est tué (sa
    /// conversation se rechargera).
    pub async fn hear(&mut self, ctx: &Ctx, stop_by: &mut Option<Instant>) -> Result<Option<Value>> {
        let deadline = *stop_by;
        tokio::select! {
            message = self.incoming.recv() => match message {
                Some(message) => Ok(Some(message)),
                None => bail!(self.stopped()),
            },
            _ = ctx.cancel.cancelled(), if deadline.is_none() => {
                *stop_by = Some(Instant::now() + STOP_GRACE);
                Ok(None)
            }
            _ = tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => {
                let _ = self.child.start_kill();
                bail!("interrompu")
            }
        }
    }

    /// Oublie ce que l'agent a déjà envoyé (une conversation rechargée est rejouée en notifications).
    pub fn skip_past(&mut self) {
        while self.incoming.try_recv().is_ok() {}
    }

    /// Pourquoi l'agent s'est arrêté, d'après la fin de sa sortie d'erreur.
    fn stopped(&self) -> String {
        let said = String::from_utf8_lossy(&self.errors.lock().unwrap()).to_string();
        format!("{} s'est arrêté. {}", self.agent.name, super::last_words(&said)).trim().to_string()
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

/// Le résultat de la demande `id` si ce message en est la réponse.
pub fn response_to(message: &Value, id: u64) -> Option<Result<Value>> {
    if message["id"].as_u64() != Some(id) || message["method"].is_string() {
        return None;
    }
    Some(match message.get("error").filter(|e| !e.is_null()) {
        Some(error) => Err(anyhow!(rpc_error(error))),
        None => Ok(message["result"].clone()),
    })
}

/// Le message d'une erreur JSON-RPC : son détail quand l'agent en donne un.
fn rpc_error(error: &Value) -> String {
    error["data"]["details"].as_str().or_else(|| error["message"].as_str()).unwrap_or("erreur inconnue").to_string()
}

/// Ce que Willy dit quand l'agent n'est pas connecté : `login` est la commande à lancer.
pub fn not_connected(agent: &ExternalAgent, login: &str) -> String {
    format!("{} n'est pas connecté à ton compte. Ouvre un terminal, lance `{login}`, connecte-toi, puis renvoie ton message.", agent.name)
}
