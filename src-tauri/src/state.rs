use crate::store::Store;
use crate::types::{Draft, EventEnvelope};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

/// Ce que Willy garde en mémoire pour une session tant que l'app tourne. Tout est au même
/// endroit pour être oublié d'un coup quand la session est supprimée.
#[derive(Default)]
pub struct SessionState {
    /// Tour en cours, avec son jeton d'interruption.
    pub running: Option<CancellationToken>,
    /// Outils autorisés « toujours ».
    pub always_allowed: HashSet<String>,
    /// Fichiers lus (ou écrits) par l'agent : on ne modifie pas un fichier existant sans l'avoir lu.
    pub known_files: HashSet<PathBuf>,
    /// Étapes du plan que l'utilisateur a choisi de passer.
    pub skipped: HashSet<usize>,
    /// Outils MCP disponibles (au début du dernier tour).
    pub mcp_tools: Vec<crate::mcp::McpTool>,
    /// Skills du projet (au début du dernier tour) : lus sur le disque une fois par tour.
    pub skills: Vec<crate::skills::Skill>,
    /// Erreurs MCP déjà signalées, pour ne pas les répéter à chaque tour.
    pub mcp_warned: HashSet<String>,
    /// Messages du superviseur arrivés pendant un tour, glissés au modèle avant son étape
    /// suivante (voir `agent_loop`).
    pub steer: Vec<String>,
    /// Message de l'utilisateur arrivé pendant un tour : il part à la fin de celui-ci.
    pub queued: Option<Draft>,
    /// Les bots qui doivent encore répondre (voir `rounds.rs`).
    pub round: crate::rounds::Round,
    /// Le bot du dernier tour : un autre ne connaît pas les fichiers que celui-là a lus.
    pub last_bot: Option<String>,
    /// Dans un salon : son superviseur doit prendre la parole dès que personne n'y parle.
    pub overseer_called: bool,
    /// Attente des réponses aux demandes d'autorisation pendant le tour en cours (ms), retirée
    /// de son temps de travail.
    pub waited_ms: u64,
}

impl SessionState {
    /// Un bot y parle, ou va le faire.
    pub fn is_busy(&self) -> bool {
        self.running.is_some() || !self.round.queue.is_empty()
    }
}

/// Réponse à une demande d'autorisation. Sans réponse, c'est non.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Oui, cette fois.
    Allow,
    /// Oui, et l'outil ne demandera plus dans cette session.
    Always,
    #[default]
    Deny,
}

/// Le verdict, avec la raison d'un refus et le nom du superviseur quand c'est lui qui répond.
#[derive(Debug, Default)]
pub struct Decision {
    pub verdict: Verdict,
    pub reason: Option<String>,
    pub by: Option<String>,
}

impl Decision {
    pub fn from_user(verdict: Verdict) -> Self {
        Decision { verdict, ..Default::default() }
    }
}

/// Émetteur d'événements d'agent (interface, journal, tests).
pub type Emitter = Arc<dyn Fn(EventEnvelope) + Send + Sync>;

pub struct AppState {
    pub store: Store,
    /// false pour `willy run` : personne ne peut répondre aux demandes d'autorisation.
    pub interactive: bool,
    /// Dossier de données de l'application (base, worktrees).
    pub data_dir: PathBuf,
    /// Où naissent les dossiers des sessions sans dossier : `~/Willy/Sessions`, dans les données en test.
    pub loose_dir: PathBuf,
    pub http: reqwest::Client,
    /// État de chaque session (voir `SessionState`).
    sessions: Mutex<HashMap<String, SessionState>>,
    /// Demandes d'autorisation en attente de réponse de l'utilisateur.
    pub pending: Mutex<HashMap<String, oneshot::Sender<Decision>>>,
    /// Projets en cours d'indexation (une seule indexation à la fois par projet).
    indexing: Mutex<HashSet<String>>,
    /// Serveurs MCP lancés.
    pub mcp: crate::mcp::Manager,
    /// Ce qui se passe, pour la fenêtre et les autres clients ; sans abonné pour `willy run`.
    pub feed: crate::feed::Feed,
    /// Tenu pendant qu'un message est enregistré et annoncé, et pendant qu'une session est relue
    /// (voir `recorded`).
    recording: Mutex<()>,
    /// Empêche le Mac de s'endormir (réglage `keep_awake`).
    pub awake: crate::awake::Awake,
    /// Journal des événements de chaque session, lu par le superviseur.
    pub journal: crate::supervise::Journal,
    /// Serveur MCP du superviseur.
    pub supervise: crate::supervise::Service,
    /// Celui des bots en CLI dans les salons.
    pub desks: crate::room::desk::Desks,
    /// Tenu par le superviseur d'un salon le temps de lancer ou relancer une session.
    pub launching: tokio::sync::Mutex<()>,
    /// Navigateurs sans fenêtre des outils `browser_*`, un par session.
    pub browsers: crate::browser::Browsers,
    /// Serveur local des cadres des canevas de design.
    pub designs: crate::canvas::Designs,
    /// Serveurs lancés par l'outil `server_start`, par session.
    pub servers: crate::servers::Servers,
    /// CLI des agents en route dans un terminal, un par session.
    pub agent_runs: crate::agents::Runs,
    /// Agents CLI dont le processus reste ouvert d'un tour à l'autre (voir `agents/rpc.rs`).
    pub connections: crate::agents::rpc::Connections,
    /// La machine de l'Assistant (voir `machine.rs`).
    pub machine: crate::machine::Machine,
    /// Les objectifs de l'Assistant et leurs réveils (voir `objectives.rs`).
    pub objectives: crate::objectives::Objectives,
    /// Les téléphones reliés (voir `remote/`).
    pub remote: crate::remote::Service,
}

/// Une indexation en cours : elle est finie quand ceci disparaît, même sur une erreur ou un arrêt.
pub struct Indexing {
    state: Arc<AppState>,
    project: String,
}

impl Drop for Indexing {
    fn drop(&mut self) {
        self.state.indexing.lock().unwrap().remove(&self.project);
    }
}

impl AppState {
    /// Réserve l'indexation du projet ; rien si elle tourne déjà.
    pub fn start_indexing(self: &Arc<Self>, project: &str) -> Option<Indexing> {
        let free = self.indexing.lock().unwrap().insert(project.to_string());
        free.then(|| Indexing { state: self.clone(), project: project.to_string() })
    }

    pub fn is_indexing(&self, project: &str) -> bool {
        self.indexing.lock().unwrap().contains(project)
    }

    pub fn new(store: Store, data_dir: PathBuf) -> Self {
        let loose_dir = if cfg!(test) {
            data_dir.join("Sessions")
        } else {
            crate::tools::home_dir().unwrap_or_default().join(crate::app_id::NAME).join("Sessions")
        };
        Self {
            store,
            interactive: true,
            data_dir,
            loose_dir,
            http: reqwest::Client::new(),
            sessions: Mutex::new(HashMap::new()),
            pending: Mutex::new(HashMap::new()),
            indexing: Mutex::new(HashSet::new()),
            mcp: crate::mcp::Manager::default(),
            feed: Default::default(),
            recording: Default::default(),
            awake: Default::default(),
            journal: crate::supervise::Journal::default(),
            supervise: crate::supervise::Service::default(),
            desks: Default::default(),
            launching: Default::default(),
            browsers: Default::default(),
            designs: Default::default(),
            servers: Default::default(),
            agent_runs: crate::agents::Runs::default(),
            connections: Default::default(),
            machine: Default::default(),
            objectives: Default::default(),
            remote: Default::default(),
        }
    }

    /// Émetteur des tours lancés dans l'app : chaque événement va aux clients, puis au journal (qui
    /// réveille le superviseur).
    pub fn emitter(self: &Arc<Self>) -> Emitter {
        let state = self.clone();
        Arc::new(move |env: EventEnvelope| {
            state.feed.agent(&env);
            state.journal.record(&env);
        })
    }

    /// Enregistre et annonce, ou relit, d'un seul geste : un client qui ouvre une session en plein
    /// tour a chaque message une fois, dans ce qu'il lit ou dans ce qui suit. `f` ne doit pas
    /// revenir ici.
    pub fn recorded<R>(&self, f: impl FnOnce() -> R) -> R {
        let _held = self.recording.lock().unwrap();
        f()
    }

    /// Demande aux clients de relire quelque chose (voir `feed::Happening::Signal`).
    pub fn signal(&self, name: &str, payload: &str) {
        self.feed.signal(name, payload);
    }

    /// Prévient l'interface qu'un serveur de la session a changé (barre des serveurs à relire).
    pub fn servers_notify(self: &Arc<Self>, session_id: &str) -> crate::servers::Notify {
        let (state, id) = (self.clone(), session_id.to_string());
        Arc::new(move || state.signal("servers", &id))
    }

    /// Pour `willy run` : personne ne répond aux demandes d'autorisation.
    pub fn headless(store: Store, data_dir: PathBuf) -> Self {
        Self { interactive: false, ..Self::new(store, data_dir) }
    }

    /// Lit ou modifie l'état d'une session (créé vide au besoin). Le verrou est tenu le temps
    /// de `f` seulement : ne rien y attendre.
    pub fn session<R>(&self, id: &str, f: impl FnOnce(&mut SessionState) -> R) -> R {
        let mut map = self.sessions.lock().unwrap();
        f(map.entry(id.to_string()).or_default())
    }

    /// Un tour est-il en cours dans cette session ?
    pub fn is_running(&self, id: &str) -> bool {
        self.sessions.lock().unwrap().get(id).is_some_and(|s| s.running.is_some())
    }

    /// Sessions où un tour est en cours.
    pub fn running(&self) -> Vec<String> {
        self.sessions.lock().unwrap().iter().filter(|(_, s)| s.running.is_some()).map(|(id, _)| id.clone()).collect()
    }

    /// Répond à une demande d'accord. Faux si elle n'attend plus : la première réponse compte.
    pub fn answer(&self, request_id: &str, decision: Decision) -> bool {
        let waiting = self.pending.lock().unwrap().remove(request_id);
        waiting.is_some_and(|tx| tx.send(decision).is_ok())
    }

    /// Le dossier de la session, et le commit auquel comparer son travail : son point de départ si
    /// elle est isolée, sinon le dernier commit.
    pub fn compared(&self, id: &str) -> anyhow::Result<(PathBuf, String)> {
        Ok((self.store.session_root(id)?, self.store.session(id)?.base.unwrap_or_else(|| "HEAD".into())))
    }

    /// Projet caché des conversations de l'Assistant, créé au premier appel.
    pub fn assistant_project(&self) -> anyhow::Result<crate::types::Project> {
        self.store.assistant_project(&self.data_dir.join("assistant"))
    }

    /// Interrompt le tour en cours ; entre deux tours, plus personne ne prend la suite.
    pub fn cancel(&self, id: &str) {
        self.session(id, |s| match &s.running {
            Some(turn) => turn.cancel(),
            None => s.round.queue.clear(),
        });
    }

    /// Des messages viennent d'être retirés du fil : leurs images partent avec eux, l'erreur du
    /// dernier tour aussi, et les clients relisent le fil. Dans un salon, les sessions qui y étaient
    /// proposées ne sont plus à choisir.
    pub fn rewound(&self, id: &str) {
        self.prune_images(id);
        let _ = self.store.prune_proposals(id);
        self.feed.clear_error(id);
        self.signal("session-reload", id);
    }

    fn prune_images(&self, id: &str) {
        if let Ok(messages) = self.store.all_messages(id) {
            let cited = messages.into_iter().flat_map(|m| m.message.images).collect();
            crate::images::prune(&self.data_dir, id, &cited);
        }
    }

    /// Oublie tout de la session (supprimée) ; son tour éventuel est interrompu.
    pub fn forget(&self, id: &str) {
        if let Some(s) = self.sessions.lock().unwrap().remove(id)
            && let Some(t) = s.running
        {
            t.cancel();
        }
        self.journal.forget(id);
        self.feed.forget(id);
        crate::images::forget(&self.data_dir, id);
        self.browsers.forget(&self.data_dir, id);
        self.servers.forget(id);
        self.desks.forget(id);
        crate::checkpoint::forget(&self.data_dir, id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deleted_session_leaves_nothing_behind() {
        let dir = crate::testing::temp_dir();
        let state = AppState::new(Store::open(&dir.join("t.db")).unwrap(), dir.clone());
        let token = CancellationToken::new();
        state.session("s", |s| {
            s.running = Some(token.clone());
            s.always_allowed.insert("bash".into());
            s.known_files.insert(PathBuf::from("a.rs"));
        });
        assert!(state.is_running("s"));
        state.forget("s");
        assert!(token.is_cancelled(), "le tour en cours est interrompu");
        assert!(!state.is_running("s"));
        assert!(state.session("s", |s| s.always_allowed.is_empty() && s.known_files.is_empty()));
        std::fs::remove_dir_all(&dir).ok();
    }
}
