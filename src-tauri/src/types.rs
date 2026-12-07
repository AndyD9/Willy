use serde::{Deserialize, Serialize};

/// Réglages globaux de Willy, enregistrés dans SQLite.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "ollama" (API native, permet de fixer num_ctx) ou "openai" (llama.cpp, LM Studio, vLLM…)
    pub provider: String,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    /// Modèle des sous-agents ; vide = même modèle que l'agent principal.
    pub subagent_model: String,
    pub context_window: u32,
    /// "manual" | "auto" | "full"
    pub permission_mode: String,
    /// Sous-agents lancés en même temps (llama.cpp : la valeur de --parallel).
    pub parallel_agents: u32,
    /// Modèle d'embeddings pour la recherche par le sens ; vide = recherche par mots seulement.
    pub embed_model: String,
    /// Serveur d'embeddings compatible OpenAI ; vide = même serveur que le chat.
    pub embed_url: String,
    pub embed_api_key: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            provider: "ollama".into(),
            base_url: "http://localhost:11434".into(),
            api_key: String::new(),
            model: String::new(),
            subagent_model: String::new(),
            context_window: 16384,
            permission_mode: "manual".into(),
            parallel_agents: 1,
            embed_model: String::new(),
            embed_url: String::new(),
            embed_api_key: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// Arguments JSON sous forme de texte (format OpenAI).
    pub arguments: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Message {
    pub role: String,
    #[serde(default)]
    pub content: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    /// Nom de l'outil, pour les messages "tool".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_error: Option<bool>,
    /// Fichiers et dossiers joints par l'utilisateur (affichage).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
    /// Contenu des pièces jointes, figé au moment de l'envoi (envoyé au modèle, pas affiché).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// Ce message est un résumé des messages précédents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_summary: Option<bool>,
    /// Id du dernier message couvert par le résumé (agent principal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_until: Option<i64>,
    /// Id de la ligne en base (non enregistré dans le JSON).
    #[serde(skip)]
    pub db_id: Option<i64>,
}

impl Message {
    pub fn system(content: String) -> Self {
        Self { role: "system".into(), content, ..Default::default() }
    }
    pub fn user(content: String) -> Self {
        Self { role: "user".into(), content, ..Default::default() }
    }
    pub fn tool_result(id: &str, name: &str, content: String, is_error: bool) -> Self {
        Self {
            role: "tool".into(),
            content,
            tool_call_id: Some(id.into()),
            name: Some(name.into()),
            is_error: Some(is_error),
            ..Default::default()
        }
    }
    /// Texte réellement envoyé au modèle.
    pub fn wire_content(&self) -> String {
        match &self.context {
            Some(ctx) if !ctx.is_empty() => format!("{ctx}\n\n{}", self.content),
            _ => self.content.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TodoItem {
    pub content: String,
    /// "pending" | "in_progress" | "completed"
    pub status: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    pub created_at: i64,
    /// Le dossier est un dépôt git (sessions isolées possibles).
    pub is_git: bool,
}

#[derive(Clone, Debug, Serialize)]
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
}

#[derive(Clone, Debug, Serialize)]
pub struct StoredMessage {
    /// Id de l'appel `task` pour les messages d'un sous-agent, sinon None.
    pub parent: Option<String>,
    pub message: Message,
}

/// Événements envoyés à l'interface pendant un tour d'agent.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    TurnStart,
    TextDelta { text: String },
    ReasoningDelta { text: String },
    /// Le texte streamé était en fait un appel d'outil : l'effacer.
    ClearText,
    AssistantEnd,
    ToolCall { id: String, name: String, arguments: String },
    ToolResult { id: String, content: String, is_error: bool },
    PermissionRequest { request_id: String, tool: String, title: String, detail: String },
    PermissionResolved { request_id: String, allowed: bool },
    Plan { items: Vec<TodoItem> },
    Usage { prompt_tokens: u64, context_window: u32 },
    Compacting,
    Compacted { summary: String, covered: usize },
    Error { message: String },
    TurnEnd,
}

#[derive(Clone, Debug, Serialize)]
pub struct EventEnvelope {
    pub session_id: String,
    pub parent: Option<String>,
    pub event: AgentEvent,
}

/// Réglages des tests d'intégration, modifiables par variables d'environnement :
/// WILLY_TEST_PROVIDER (ollama|openai), WILLY_TEST_URL, WILLY_TEST_MODEL.
#[cfg(test)]
pub fn test_settings() -> Settings {
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_string());
    Settings {
        provider: env("WILLY_TEST_PROVIDER", "ollama"),
        base_url: env("WILLY_TEST_URL", "http://localhost:11434"),
        model: env("WILLY_TEST_MODEL", "llama3.2:latest"),
        permission_mode: "full".into(),
        ..Default::default()
    }
}
