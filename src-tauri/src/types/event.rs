//! Ce qui se passe pendant un tour, tel que les clients le reçoivent (voir `feed.rs`).

use super::{Draft, TodoItem};
use serde::{Deserialize, Serialize};

/// Comment un tour s'est terminé. À chaque client de choisir comment le dire.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Done,
    Failed,
    /// Arrêté par l'utilisateur, le superviseur ou le budget d'un objectif.
    Stopped,
}

/// Événements envoyés aux clients pendant un tour d'agent (voir `feed.rs`).
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    TurnStart,
    TextDelta {
        text: String,
    },
    ReasoningDelta {
        text: String,
    },
    /// Le texte streamé était en fait un appel d'outil : l'effacer.
    ClearText,
    AssistantEnd,
    ToolCall {
        id: String,
        name: String,
        arguments: String,
    },
    ToolResult {
        id: String,
        content: String,
        is_error: bool,
        /// Noms des images du résultat (voir `images`).
        #[serde(skip_serializing_if = "Vec::is_empty")]
        images: Vec<String>,
    },
    PermissionRequest {
        request_id: String,
        /// L'appel d'outil qui la demande, sous lequel la montrer.
        #[serde(skip_serializing_if = "Option::is_none")]
        call: Option<String>,
        tool: String,
        title: String,
        detail: String,
        /// La modification d'un fichier ordinaire du projet, montrée : elle se relit et s'annule. Le
        /// téléphone demande Face ID pour tout le reste.
        ordinary: bool,
    },
    PermissionResolved {
        request_id: String,
        allowed: bool,
    },
    /// Un message vient d'être enregistré : de l'utilisateur, ou d'`origin` (superviseur, réveil).
    UserMessage {
        text: String,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<String>,
        /// Images jointes, gardées par `images` : le fil les montre sous ce message.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        images: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        origin: Option<String>,
        /// Voir `Draft::sent_id`.
        #[serde(skip_serializing_if = "Option::is_none")]
        sent_id: Option<String>,
    },
    /// Le message qui partira à la fin du tour ; aucun s'il est parti ou annulé.
    Queued {
        message: Option<Draft>,
    },
    /// Un agent CLI (`by`) pilote la session ; `active` = false quand l'utilisateur a repris la main.
    Supervision {
        by: String,
        active: bool,
    },
    Plan {
        items: Vec<TodoItem>,
    },
    Usage {
        usage: ContextUsage,
    },
    Stats {
        stats: Stats,
    },
    /// Ce que la session a consommé jusqu'ici, bot par bot.
    Spent {
        spent: Vec<crate::store::Spent>,
    },
    /// llama.cpp : lecture du prompt en cours (tokens lus sur le total, dont repris du cache).
    PromptProgress {
        processed: u64,
        total: u64,
        cache: u64,
    },
    /// Titre de session proposé par le modèle des titres.
    Title {
        title: String,
    },
    Compacting,
    Compacted {
        summary: String,
        covered: usize,
    },
    Error {
        message: String,
    },
    /// Information non bloquante (gestion du contexte, etc.).
    Notice {
        message: String,
    },
    /// Une session proposée dans ce salon, nouvelle ou qui a changé.
    Proposal {
        proposal: Box<crate::store::Proposal>,
    },
    /// Des nouvelles, enregistrées dans le salon, de la session lancée par cette proposition.
    Report {
        proposal: String,
        text: String,
    },
    /// Plusieurs bots répondent : ceux qui parleront après celui-ci, et les réponses qu'ils se sont
    /// demandées entre eux (`used`) sur ce qui leur est permis (`max`).
    Round {
        queue: Vec<String>,
        used: u32,
        max: u32,
    },
    /// `next` : un autre tour suit aussitôt (message en attente, bot suivant).
    TurnEnd {
        outcome: Outcome,
        next: bool,
    },
}

/// Occupation du contexte de l'agent principal, par catégorie (en tokens).
#[derive(Clone, Debug, Default, Serialize)]
pub struct ContextUsage {
    pub prompt_tokens: u64,
    pub context_window: u32,
    pub system: u64,
    pub tools: u64,
    pub messages: u64,
    pub summary: u64,
    /// Part de la fenêtre à partir de laquelle Willy résume.
    pub threshold: f64,
    /// true = estimation (aucun appel au modèle encore), false = chiffre du serveur.
    pub estimated: bool,
}

/// Mesures d'un appel au modèle (llama.cpp : `timings`, Ollama : durées).
#[derive(Clone, Debug, Default, Serialize)]
pub struct Stats {
    pub prompt_tokens: Option<u64>,
    /// Tokens du prompt repris du cache du serveur.
    pub cached_tokens: Option<u64>,
    pub prompt_ms: Option<f64>,
    pub gen_tokens: Option<u64>,
    pub gen_ms: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct EventEnvelope {
    pub session_id: String,
    pub parent: Option<String>,
    /// Le bot dont c'est le tour ; aucun pour ce qui se passe hors d'un tour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
    pub event: AgentEvent,
}
