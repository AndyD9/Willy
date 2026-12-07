use crate::store::Store;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

pub struct AppState {
    pub store: Store,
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
}

impl AppState {
    pub fn new(store: Store, data_dir: PathBuf) -> Self {
        Self {
            store,
            data_dir,
            http: reqwest::Client::new(),
            running: Mutex::new(HashMap::new()),
            pending: Mutex::new(HashMap::new()),
            always_allowed: Mutex::new(HashMap::new()),
            indexing: Mutex::new(HashSet::new()),
        }
    }
}
