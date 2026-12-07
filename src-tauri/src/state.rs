use crate::store::Store;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

pub struct AppState {
    pub store: Store,
    /// false pour `willy run` : personne ne peut répondre aux demandes d'autorisation.
    pub interactive: bool,
    /// Dossier de données de l'application (base, worktrees).
    pub data_dir: PathBuf,
    pub http: reqwest::Client,
    /// Sessions en cours de tour, avec leur jeton d'interruption.
    pub running: Mutex<HashMap<String, CancellationToken>>,
    /// Demandes d'autorisation en attente de réponse de l'utilisateur.
    pub pending: Mutex<HashMap<String, oneshot::Sender<String>>>,
    /// Outils autorisés « toujours » pour une session.
    pub always_allowed: Mutex<HashMap<String, HashSet<String>>>,
    /// Projets en cours d'indexation (une seule indexation à la fois par projet).
    pub indexing: Mutex<HashSet<String>>,
    /// Fichiers lus (ou écrits) par l'agent dans chaque session : on ne modifie pas un
    /// fichier existant sans l'avoir lu.
    pub known_files: Mutex<HashMap<String, HashSet<PathBuf>>>,
    /// Plans à confier à l'orchestrateur à la fin de l'étape en cours.
    pub handoff: Mutex<HashMap<String, Vec<crate::types::TodoItem>>>,
    /// Sessions où l'utilisateur a demandé un plan (`/plan`).
    pub plan_requested: Mutex<HashSet<String>>,
    /// Étapes du plan que l'utilisateur a choisi de passer.
    pub skipped: Mutex<HashMap<String, HashSet<usize>>>,
    /// Serveurs MCP lancés.
    pub mcp: crate::mcp::Manager,
    /// Outils MCP disponibles dans chaque session (au début de son dernier tour).
    pub mcp_tools: Mutex<HashMap<String, Vec<crate::mcp::McpTool>>>,
    /// Erreurs MCP déjà signalées, pour ne pas les répéter à chaque tour.
    pub mcp_warned: Mutex<HashSet<String>>,
}

impl AppState {
    pub fn new(store: Store, data_dir: PathBuf) -> Self {
        Self {
            store,
            interactive: true,
            data_dir,
            http: reqwest::Client::new(),
            running: Mutex::new(HashMap::new()),
            pending: Mutex::new(HashMap::new()),
            always_allowed: Mutex::new(HashMap::new()),
            indexing: Mutex::new(HashSet::new()),
            known_files: Mutex::new(HashMap::new()),
            handoff: Mutex::new(HashMap::new()),
            plan_requested: Mutex::new(HashSet::new()),
            skipped: Mutex::new(HashMap::new()),
            mcp: crate::mcp::Manager::default(),
            mcp_tools: Mutex::new(HashMap::new()),
            mcp_warned: Mutex::new(HashSet::new()),
        }
    }
}
