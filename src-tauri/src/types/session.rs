//! Un projet, une session et ce qui la décrit : son plan, ses modèles, le superviseur de son salon.

use serde::{Deserialize, Serialize};

fn pending() -> String {
    "pending".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TodoItem {
    pub content: String,
    /// "pending" | "in_progress" | "completed" | "skipped" (« pending » si le modèle l'omet)
    #[serde(default = "pending")]
    pub status: String,
    /// L'étape ne dépend pas de la précédente : l'orchestrateur peut les lancer ensemble.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub independent: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    pub created_at: i64,
    /// Le dossier est la racine d'un dépôt git (sessions isolées possibles). Pas un de ses sous-dossiers : la
    /// copie d'une session est celle du dépôt entier, elle n'y travaillerait pas au bon endroit.
    pub is_git: bool,
    /// Dossier créé par Willy pour une session commencée sans dossier (`store/loose.rs`) : le projet
    /// n'a qu'elle, et il n'est pas dans Dossiers tant qu'on ne l'y range pas.
    pub loose: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Session {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
    /// Dossier du worktree git si la session est isolée.
    pub worktree: Option<String>,
    pub branch: Option<String>,
    /// Commit de départ de la session isolée.
    pub base: Option<String>,
    /// Mode d'autorisation propre à la session (sinon celui des réglages).
    pub permission_mode: Option<String>,
    /// Qui a piloté la session : un agent CLI (voir `supervise/`), ou le superviseur du salon.
    pub supervisor: Option<String>,
    /// L'utilisateur a repris la main : le superviseur ne peut plus agir sur la session.
    pub supervision_off: bool,
    /// Temps de travail de l'agent dans la session (durée des tours, sans l'attente des
    /// autorisations), en millisecondes.
    pub work_ms: i64,
    /// Le bot principal : il répond quand personne n'est cité. None quand la session appartient à
    /// un agent en terminal (`agent`).
    pub lead: Option<String>,
    /// Les bots présents, dans l'ordre de leur arrivée.
    pub bots: Vec<String>,
    /// Le modèle choisi pour un bot dans cette session seulement, à la place de celui de ses réglages.
    pub models: std::collections::BTreeMap<String, SessionModel>,
    /// Agent CLI sans chat qui mène la session dans son terminal, à la place des bots.
    pub agent: Option<String>,
    /// Cet agent a déjà été lancé dans la session : le relancer reprend sa conversation.
    pub agent_started: bool,
    /// Lot de la session : les sessions lancées ensemble sur la même demande, une par bot,
    /// portent le même (voir `batch.rs`).
    pub batch: Option<String>,
    /// Session dont celle-ci est la suite (« Continuer dans une nouvelle session »).
    pub continued_from: Option<String>,
    /// Le salon du projet : on y discute, personne n'y modifie de fichier (voir `room.rs`).
    pub room: bool,
    /// Dans un salon, le bot qui y lance des sessions sans attendre l'utilisateur.
    pub overseer: Option<Overseer>,
    /// Le salon d'où elle a été lancée, tant qu'il n'a pas été vidé.
    pub asked_in: Option<String>,
}

/// Le modèle d'un bot dans une session (`Settings::in_session`). `server` : celui d'un bot à modèle ;
/// vide pour un bot qui passe par un agent CLI.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionModel {
    pub server: String,
    pub model: String,
}

/// Le superviseur d'un salon (voir `room/overseer.rs`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Overseer {
    pub bot: String,
    /// Il répond aux demandes d'accord de ses sessions à la place de l'utilisateur.
    #[serde(default)]
    pub answers: bool,
}
