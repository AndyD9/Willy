use serde::{Deserialize, Serialize};

/// Un serveur de modèles.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    pub id: String,
    pub name: String,
    /// "ollama" (API native, permet de fixer num_ctx) ou "openai" (llama.cpp, LM Studio, vLLM…)
    pub provider: String,
    pub base_url: String,
    /// Sa clé, remplie en lisant les réglages (voir `store/keys.rs`) : ni enregistrée avec eux, ni montrée.
    #[serde(skip_serializing)]
    pub api_key: String,
    /// Où sa clé est rangée (`secrets.rs`) ; vide = il n'en a pas.
    pub key: String,
    /// Contexte disponible par requête (llama.cpp : par slot).
    pub context_window: u32,
    /// Requêtes traitées en parallèle (llama.cpp : --parallel).
    pub slots: u32,
}

impl Default for Server {
    fn default() -> Self {
        Server {
            id: "main".into(),
            name: "Principal".into(),
            provider: "ollama".into(),
            base_url: "http://localhost:11434".into(),
            api_key: String::new(),
            key: String::new(),
            context_window: 16384,
            slots: 1,
        }
    }
}

/// Le modèle et les options d'un rôle (agent principal, sous-agent, résumé…).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Role {
    /// Identifiant du serveur ; vide = celui de l'agent principal.
    pub server: String,
    /// Vide = le modèle de l'agent principal (pour les embeddings et les titres : rôle désactivé).
    pub model: String,
    /// "" = réglage par défaut du rôle, "on", "off".
    pub thinking: String,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    /// Contexte du modèle de ce rôle quand il diffère de celui du serveur (LM Studio et Ollama
    /// ont un contexte par modèle). Lu sur le serveur avant chaque tour, pas un réglage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u32>,
    /// Images envoyées au modèle : "" = selon ce que le serveur annonce (`vision`), "on", "off".
    pub images: String,
    /// Le serveur annonce que ce modèle lit les images. Lu avant chaque tour, pas un réglage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vision: Option<bool>,
    /// Ce modèle sait-il appeler des outils ? Lu avant chaque tour ; si le serveur n'en dit rien, la
    /// réponse de l'essai des réglages (`llm::try_tools`). Non : le bot discute, sans lire les fichiers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<bool>,
    /// Tokens que ce modèle peut écrire dans une réponse. Lu avant chaque tour, pas un réglage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_output: Option<u32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Roles {
    pub main: Role,
    pub subagent: Role,
    pub summary: Role,
    pub title: Role,
    pub embed: Role,
}

/// Un agent en ligne de commande (Claude Code, Codex…) qui peut mener une session à
/// la place de la boucle de Willy, dans un terminal. Voir `agents.rs`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExternalAgent {
    pub id: String,
    /// Nom affiché.
    pub name: String,
    /// Programme lancé, tel qu'on le tape dans un terminal.
    pub command: String,
    /// Arguments d'une nouvelle conversation. `{session}` = id de la session Willy (un UUID).
    pub args: Vec<String>,
    /// Arguments pour reprendre la conversation de la session.
    pub resume_args: Vec<String>,
    /// Laisser au CLI les clés d'API trouvées dans l'environnement. Par défaut Willy les retire,
    /// pour que le CLI passe par l'abonnement de l'utilisateur et pas par l'API.
    pub keep_api_keys: bool,
    /// Protocole par lequel Willy converse avec le CLI sans terminal, dans le fil de la session :
    /// "claude" (sortie JSON de Claude Code, voir `agents/chat.rs`), "codex" (voir `agents/codex.rs`) ou
    /// "acp" (Agent Client Protocol, voir `agents/acp.rs`). Vide = terminal seulement.
    pub chat: String,
    /// Arguments qui lancent le CLI dans ce protocole, quand ce ne sont pas ceux du terminal
    /// (`app-server` pour Codex).
    pub chat_args: Vec<String>,
}

/// Réglages globaux de Willy, enregistrés dans SQLite.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub servers: Vec<Server>,
    pub roles: Roles,
    /// "manual" | "auto" | "full"
    pub permission_mode: String,
    /// Sous-agents lancés en même temps (au plus le nombre de slots du serveur).
    pub parallel_agents: u32,
    /// llama.cpp : réserver le slot 0 à l'agent principal pour que les sous-agents
    /// n'effacent pas son cache.
    pub pin_slots: bool,
    /// Un plan d'au moins 4 étapes est exécuté par l'orchestrateur, un sous-agent par étape.
    pub auto_split: bool,
    /// Les images renvoyées par les outils (captures…) s'affichent dans le fil.
    pub show_images: bool,
    /// Finesse des images envoyées à un modèle qui les lit : "low", "" (normale) ou "high".
    /// Plus fines, elles coûtent plus de tokens (voir `images::max_side`).
    pub image_detail: String,
    /// Contexte utile (tokens) : Willy gère l'historique comme si la fenêtre faisait au plus
    /// cette taille. Les petits modèles se dégradent (répétitions, boucles) bien avant la fin
    /// d'une grande fenêtre. 0 = toute la fenêtre du serveur.
    pub useful_context: u32,
    /// Serveur MCP local qui laisse un agent CLI piloter Willy (voir `supervise/`).
    pub supervise_enabled: bool,
    pub supervise_port: u16,
    /// Agents CLI : les préréglages, puis ceux ajoutés à la main.
    pub agents: Vec<ExternalAgent>,
    /// Les bots : les préréglages, puis ceux de l'utilisateur (voir `bots.rs`).
    pub bots: Vec<crate::bots::Bot>,
    /// Celui qui mène les nouvelles sessions (voir `Settings::default_bot`).
    pub default_bot: String,
    /// Réponses que les bots peuvent se demander entre eux après un message (voir `rounds.rs`).
    pub bot_replies: u32,
    /// Sessions que le superviseur d'un salon fait travailler en même temps, et celles qu'il lance ou
    /// relance après un message de l'utilisateur (voir `room/overseer.rs`).
    pub overseer_sessions: u32,
    pub overseer_launches: u32,
    /// Empêcher le Mac de s'endormir tant que Willy est ouvert (voir `awake.rs`).
    pub keep_awake: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            servers: vec![Server::default()],
            roles: Roles::default(),
            permission_mode: "manual".into(),
            parallel_agents: 1,
            pin_slots: false,
            auto_split: true,
            show_images: true,
            image_detail: String::new(),
            useful_context: DEFAULT_USEFUL_CONTEXT,
            supervise_enabled: false,
            supervise_port: crate::app_id::DEFAULT_SUPERVISE_PORT,
            agents: crate::agents::presets(),
            bots: crate::bots::presets(),
            default_bot: crate::bots::ZABRICO.into(),
            bot_replies: crate::rounds::DEFAULT_REPLIES,
            overseer_sessions: crate::room::overseer::DEFAULT_SESSIONS,
            overseer_launches: crate::room::overseer::DEFAULT_LAUNCHES,
            keep_awake: false,
        }
    }
}

/// Les rôles pour lesquels Willy appelle un modèle.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum RoleName {
    Main,
    Subagent,
    Summary,
    Title,
    Embed,
}

impl RoleName {
    /// Rôles qui font tourner un agent ou un résumé : ceux dont le contexte compte.
    pub const AGENTS: [RoleName; 3] = [RoleName::Main, RoleName::Subagent, RoleName::Summary];
}

/// Contexte utile par défaut : au-delà, les modèles locaux courants perdent le fil.
pub const DEFAULT_USEFUL_CONTEXT: u32 = 65536;

/// Tokens max. par réponse des agents, sauf réglage contraire (réflexion comprise).
pub const AGENT_MAX_TOKENS: u32 = 32768;

/// Tout ce qu'il faut pour appeler un modèle dans un rôle donné.
#[derive(Clone, Debug, Default)]
pub struct Endpoint {
    /// Id du serveur dans les réglages : c'est à lui que les tokens sont comptés.
    pub server: String,
    pub provider: String,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub context_window: u32,
    /// Fenêtre sur laquelle Willy cale la gestion du contexte : au plus `context_window`,
    /// et au plus le contexte utile des réglages.
    pub budget_window: u32,
    pub slots: u32,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    /// None = ne rien demander au serveur (réglage du modèle).
    pub thinking: Option<bool>,
    /// llama.cpp : slot imposé (`id_slot`).
    pub slot: Option<u32>,
    /// Le modèle reçoit les images des outils (réglage du rôle, sinon ce que le serveur annonce).
    pub vision: bool,
    /// Le modèle ne sait pas appeler d'outils : il ne reçoit pas leurs définitions.
    pub chat_only: bool,
}

impl Settings {
    /// Ce qui se lit encore de réglages refusés en bloc : un bot ou un serveur abîmé, ou écrit par une
    /// version plus récente, n'emporte pas les autres avec lui.
    fn salvage(v: serde_json::Value) -> Settings {
        let reads = |key: &str, value: &serde_json::Value| serde_json::from_value::<Settings>(serde_json::json!({ key: value })).is_ok();
        let mut kept = serde_json::Map::new();
        for (key, mut value) in v.as_object().cloned().into_iter().flatten() {
            if let Some(list) = value.as_array_mut() {
                list.retain(|one| reads(&key, &serde_json::json!([one])));
                if list.is_empty() {
                    continue;
                }
            }
            if reads(&key, &value) {
                kept.insert(key, value);
            }
        }
        serde_json::from_value(kept.into()).unwrap_or_default()
    }

    /// Les réglages enregistrés se lisent-ils en entier ? Sinon `from_json` en perd une partie.
    pub fn reads_whole(v: &serde_json::Value) -> bool {
        v.get("servers").is_none() || serde_json::from_value::<Settings>(v.clone()).is_ok()
    }

    /// Lit les réglages enregistrés, y compris l'ancien format à un seul serveur.
    pub fn from_json(v: serde_json::Value) -> Settings {
        if v.get("servers").is_some() {
            let mut s: Settings = serde_json::from_value(v.clone()).unwrap_or_else(|_| Settings::salvage(v));
            // Un préréglage apparu dans une version plus récente rejoint la liste enregistrée.
            for preset in crate::agents::presets() {
                match s.agents.iter_mut().find(|a| a.id == preset.id) {
                    // Le protocole de chat tient au programme, pas à un choix de l'utilisateur.
                    Some(saved) => {
                        saved.chat = preset.chat;
                        saved.chat_args = preset.chat_args;
                    }
                    None => s.agents.push(preset),
                }
            }
            crate::bots::complete(&mut s.bots);
            return s;
        }
        let str_of = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let mut s = Settings::default();
        let server = &mut s.servers[0];
        if let Some(p) = v["provider"].as_str() {
            server.provider = p.into();
        }
        if let Some(u) = v["base_url"].as_str() {
            server.base_url = u.into();
        }
        server.api_key = str_of("api_key");
        if let Some(c) = v["context_window"].as_u64() {
            server.context_window = c as u32;
        }
        let parallel = v["parallel_agents"].as_u64().unwrap_or(1) as u32;
        server.slots = parallel.max(1);
        s.parallel_agents = parallel.max(1);
        if let Some(m) = v["permission_mode"].as_str() {
            s.permission_mode = m.into();
        }
        s.roles.main.model = str_of("model");
        s.roles.subagent.model = str_of("subagent_model");
        s.roles.embed.model = str_of("embed_model");
        let embed_url = str_of("embed_url");
        if !embed_url.trim().is_empty() {
            s.servers.push(Server {
                id: "embed".into(),
                name: "Embeddings".into(),
                provider: "openai".into(),
                base_url: embed_url,
                api_key: str_of("embed_api_key"),
                ..Server::default()
            });
            s.roles.embed.server = "embed".into();
        }
        s
    }

    /// Réglages d'un seul serveur et d'un seul modèle (tests).
    #[cfg(test)]
    pub fn single(provider: &str, base_url: &str, model: &str, context_window: u32) -> Settings {
        let mut s = Settings::default();
        s.servers[0] = Server {
            provider: provider.into(),
            base_url: base_url.into(),
            context_window,
            ..Server::default()
        };
        s.roles.main.model = model.into();
        s.permission_mode = "full".into();
        s
    }

    pub fn agent(&self, id: &str) -> Option<&ExternalAgent> {
        self.agents.iter().find(|a| a.id == id)
    }

    pub fn server(&self, id: &str) -> Option<&Server> {
        self.servers.iter().find(|s| s.id == id)
    }

    fn main_server(&self) -> Server {
        self.server(&self.roles.main.server).or(self.servers.first()).cloned().unwrap_or_default()
    }

    /// La fenêtre limitée au contexte utile (jamais sous 8k, pour garder de la place au travail).
    pub fn budget_window(&self, window: u32) -> u32 {
        if self.useful_context == 0 { window } else { window.min(self.useful_context.max(8192)) }
    }

    fn role(&self, role: RoleName) -> &Role {
        match role {
            RoleName::Main => &self.roles.main,
            RoleName::Subagent => &self.roles.subagent,
            RoleName::Summary => &self.roles.summary,
            RoleName::Title => &self.roles.title,
            RoleName::Embed => &self.roles.embed,
        }
    }

    pub fn role_mut(&mut self, role: RoleName) -> &mut Role {
        match role {
            RoleName::Main => &mut self.roles.main,
            RoleName::Subagent => &mut self.roles.subagent,
            RoleName::Summary => &mut self.roles.summary,
            RoleName::Title => &mut self.roles.title,
            RoleName::Embed => &mut self.roles.embed,
        }
    }

    /// Reprend de `live` ce qui a été lu sur les serveurs (contexte, slots, contexte par rôle),
    /// sans toucher aux autres réglages. `bot` : celui du tour, dont le modèle tenait le rôle
    /// principal (voir `for_bot`).
    pub fn take_detected(&mut self, live: &Settings, bot: &str) {
        for from in &live.servers {
            if let Some(to) = self.servers.iter_mut().find(|x| x.id == from.id) {
                (to.context_window, to.slots) = (from.context_window, from.slots);
            }
        }
        for role in RoleName::AGENTS {
            let read = live.role(role).clone();
            let own = role == RoleName::Main && self.bot_role_mut(bot).is_some();
            let to = if own { self.bot_role_mut(bot) } else { Some(self.role_mut(role)) };
            // Ce qui a été lu vaut pour le modèle du tour : un autre a pu être choisi entre-temps, ou
            // la session en avoir pris un autre que celui des réglages (`in_session`).
            if let Some(to) = to.filter(|to| to.model == read.model) {
                (to.context_window, to.vision, to.max_output, to.tools) = (read.context_window, read.vision, read.max_output, read.tools);
            }
        }
    }

    /// Le serveur et le modèle réellement utilisés par un rôle.
    pub fn role_target(&self, role: RoleName) -> (Server, String) {
        let r = self.role(role);
        let optional = matches!(role, RoleName::Title | RoleName::Embed);
        if r.model.trim().is_empty() && !optional {
            return (self.main_server(), self.roles.main.model.clone());
        }
        let server = if r.server.is_empty() { self.main_server() } else { self.server(&r.server).cloned().unwrap_or_else(|| self.main_server()) };
        (server, r.model.clone())
    }

    /// Le modèle d'un rôle reçoit les images. Un rôle sans modèle suit l'agent principal, dont
    /// il prend le modèle.
    pub fn sees_images(&self, role: RoleName) -> bool {
        let r = self.model_role(role);
        match r.images.as_str() {
            "on" => true,
            "off" => false,
            _ => r.vision.unwrap_or(false),
        }
    }

    /// Le rôle qui dit tout du modèle de celui-ci : l'agent principal s'il n'a pas le sien.
    fn model_role(&self, role: RoleName) -> &Role {
        let own = self.role(role);
        if own.model.trim().is_empty() { &self.roles.main } else { own }
    }

    /// Le serveur, le modèle et les options d'un rôle. Un rôle sans modèle reprend l'agent
    /// principal, sauf les titres et les embeddings (rôle désactivé : modèle vide).
    pub fn endpoint(&self, role: RoleName) -> Endpoint {
        let r = self.role(role);
        let (server, model) = self.role_target(role);
        let window = r.context_window.unwrap_or(server.context_window).max(2048);
        // Résumés et titres : pas de réflexion, peu de hasard, longueur bornée.
        let utility = matches!(role, RoleName::Summary | RoleName::Title);
        let thinking = match r.thinking.as_str() {
            "on" => Some(true),
            "off" => Some(false),
            _ if utility => Some(false),
            _ => None,
        };
        let told = self.model_role(role);
        let max_tokens = r.max_tokens.or(match role {
            RoleName::Summary => Some(2000),
            RoleName::Title => Some(40),
            RoleName::Embed => None,
            // Agents : filet de sécurité si le modèle part en boucle sans que Willy le voie.
            RoleName::Main | RoleName::Subagent => Some(AGENT_MAX_TOKENS),
        });
        Endpoint {
            server: server.id,
            provider: server.provider,
            base_url: server.base_url,
            api_key: server.api_key,
            model,
            context_window: window,
            budget_window: self.budget_window(window),
            slots: server.slots.max(1),
            temperature: r.temperature.or(if utility { Some(0.2) } else { None }),
            // Un fournisseur en ligne refuse une réponse plus longue que ce que le modèle sait écrire.
            max_tokens: max_tokens.map(|asked| told.max_output.map_or(asked, |most| asked.min(most))),
            thinking,
            slot: None,
            vision: self.sees_images(role),
            chat_only: told.tools == Some(false),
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
    /// Images renvoyées par l'outil, gardées par `images` pour le fil.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    /// Le modèle reçoit ces images (il sait les lire) : `Some(true)` tant qu'elles lui sont envoyées,
    /// `Some(false)` une fois retirées de ce qu'il voit pour faire de la place. Absent : il n'en
    /// lit que la mention.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<bool>,
    /// Estimation des tokens que ces images coûtent au modèle, à la taille où elles lui partent.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub image_tokens: u32,
    /// Les images à joindre à la requête, chargées juste avant l'envoi (jamais enregistrées).
    #[serde(skip)]
    pub pictures: Vec<crate::images::Encoded>,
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
    /// Message écrit par le superviseur de ce nom (voir `Session::supervisor`), pas par l'utilisateur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// Le bot qui a écrit cette réponse (ou lancé cet outil). Absent des messages de l'utilisateur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
    /// Dans un salon, ce message donne des nouvelles de la session lancée par cette proposition (voir
    /// `room.rs`) : Willy l'a écrit, pas l'utilisateur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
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
    /// Une réponse du modèle, sans appel d'outil.
    pub fn assistant(content: String) -> Self {
        Self { role: "assistant".into(), content, ..Default::default() }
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
    /// Message du superviseur, affiché comme tel et marqué pour le modèle.
    pub fn supervisor(content: String, origin: &str) -> Self {
        Self { role: "user".into(), content, origin: Some(origin.into()), ..Default::default() }
    }
    /// Écrit par l'utilisateur, ou par un superviseur à sa place.
    pub fn is_from_user(&self) -> bool {
        self.role == "user" && self.is_summary != Some(true) && self.report.is_none()
    }
    /// Texte réellement envoyé au modèle.
    pub fn wire_content(&self) -> String {
        let content = match &self.origin {
            _ if self.report.is_some() => format!("{REPORT_TAG}\n{}", self.content),
            Some(_) => format!("{SUPERVISOR_TAG} {}", self.content),
            None => self.content.clone(),
        };
        match &self.context {
            Some(ctx) if !ctx.is_empty() => format!("{ctx}\n\n{content}"),
            _ => content,
        }
    }
}

/// En tête des nouvelles d'une session, dans le salon qui l'a lancée.
pub const REPORT_TAG: &str = "[Willy] News of a session started from this room:";

/// Marque des messages du superviseur dans ce que lit le modèle local.
pub const SUPERVISOR_TAG: &str = "[Supervisor]";

fn is_zero(n: &u32) -> bool {
    *n == 0
}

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

#[derive(Clone, Debug, Serialize)]
pub struct StoredMessage {
    /// Id de l'appel `task` pour les messages d'un sous-agent, sinon None.
    pub parent: Option<String>,
    pub message: Message,
}

/// Un message de l'utilisateur à envoyer, ou qui attend la fin du tour en cours.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub text: String,
    #[serde(default)]
    pub attachments: Vec<String>,
    /// Donné par le client qui l'écrit et l'affiche déjà : il reconnaît son message quand Willy
    /// l'annonce à tous (`UserMessage`), et ne l'affiche pas deux fois.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_id: Option<String>,
}

impl Draft {
    /// Ajoute un message à celui-ci : textes à la suite, pièces jointes sans doublon.
    pub fn append(&mut self, other: Draft) {
        self.text = [self.text.as_str(), &other.text].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
        for a in other.attachments {
            if !self.attachments.contains(&a) {
                self.attachments.push(a);
            }
        }
    }
}

impl<T: Into<String>> From<T> for Draft {
    fn from(text: T) -> Self {
        Draft { text: text.into(), ..Draft::default() }
    }
}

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
    TextDelta { text: String },
    ReasoningDelta { text: String },
    /// Le texte streamé était en fait un appel d'outil : l'effacer.
    ClearText,
    AssistantEnd,
    ToolCall { id: String, name: String, arguments: String },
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
    PermissionResolved { request_id: String, allowed: bool },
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
    Queued { message: Option<Draft> },
    /// Un agent CLI (`by`) pilote la session ; `active` = false quand l'utilisateur a repris la main.
    Supervision { by: String, active: bool },
    Plan { items: Vec<TodoItem> },
    Usage { usage: ContextUsage },
    Stats { stats: Stats },
    /// Ce que la session a consommé jusqu'ici, bot par bot.
    Spent { spent: Vec<crate::store::Spent> },
    /// llama.cpp : lecture du prompt en cours (tokens lus sur le total, dont repris du cache).
    PromptProgress { processed: u64, total: u64, cache: u64 },
    /// Titre de session proposé par le modèle des titres.
    Title { title: String },
    Compacting,
    Compacted { summary: String, covered: usize },
    Error { message: String },
    /// Information non bloquante (gestion du contexte, etc.).
    Notice { message: String },
    /// Une session proposée dans ce salon, nouvelle ou qui a changé.
    Proposal { proposal: Box<crate::store::Proposal> },
    /// Des nouvelles, enregistrées dans le salon, de la session lancée par cette proposition.
    Report { proposal: String, text: String },
    /// Plusieurs bots répondent : ceux qui parleront après celui-ci, et les réponses qu'ils se sont
    /// demandées entre eux (`used`) sur ce qui leur est permis (`max`).
    Round { queue: Vec<String>, used: u32, max: u32 },
    /// `next` : un autre tour suit aussitôt (message en attente, bot suivant).
    TurnEnd { outcome: Outcome, next: bool },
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

/// Réglages des tests d'intégration, modifiables par variables d'environnement :
/// WILLY_TEST_PROVIDER (ollama|openai), WILLY_TEST_URL, WILLY_TEST_MODEL, et WILLY_TEST_API_KEY
/// pour un serveur lancé avec une clé.
#[cfg(test)]
pub fn test_settings() -> Settings {
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_string());
    let mut s = Settings::single(
        &env("WILLY_TEST_PROVIDER", "ollama"),
        &env("WILLY_TEST_URL", "http://localhost:11434"),
        &env("WILLY_TEST_MODEL", "llama3.2:latest"),
        16384,
    );
    s.servers[0].api_key = env("WILLY_TEST_API_KEY", "");
    s
}

#[cfg(test)]
mod settings_tests {
    use super::*;

    /// Les réglages enregistrés avant les agents CLI reçoivent les préréglages ; ceux qui ont
    /// déjà une liste la gardent, complétée des préréglages qui lui manquent.
    #[test]
    fn saved_settings_get_the_agent_presets() {
        let presets = crate::agents::presets();
        let before = Settings::from_json(serde_json::json!({ "servers": [] }));
        assert_eq!(before.agents, presets);
        let mine = serde_json::json!({
            "servers": [],
            "agents": [
                { "id": "claude", "name": "Claude Code", "command": "claude", "keep_api_keys": true },
                { "id": "custom-aider", "name": "Aider", "command": "aider" },
            ],
        });
        let s = Settings::from_json(mine);
        let ids: Vec<&str> = s.agents.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["claude", "custom-aider", "codex", "opencode"]);
        assert!(s.agent("claude").unwrap().keep_api_keys, "le réglage de l'utilisateur est gardé");
        // Enregistré avant que Willy sache converser avec lui dans le fil : il le sait maintenant.
        assert_eq!(s.agent("claude").unwrap().chat, crate::agents::chat::CLAUDE);
        let codex = s.agent("codex").unwrap();
        assert_eq!((codex.chat.as_str(), codex.chat_args.as_slice()), (crate::agents::codex::CODEX, &["app-server".to_string()][..]));
        assert_eq!(s.agent("custom-aider").unwrap().chat, "");
        assert!(s.agent("inconnu").is_none());
    }

    #[test]
    fn old_settings_are_migrated_without_loss() {
        let old = serde_json::json!({
            "provider": "openai", "base_url": "http://localhost:8080/v1", "api_key": "k",
            "model": "qwen", "subagent_model": "", "context_window": 344064, "permission_mode": "auto",
            "parallel_agents": 2, "embed_model": "emb", "embed_url": "http://localhost:8081/v1", "embed_api_key": ""
        });
        let s = Settings::from_json(old);
        let main = s.endpoint(RoleName::Main);
        assert_eq!((main.provider.as_str(), main.base_url.as_str(), main.api_key.as_str(), main.model.as_str()), ("openai", "http://localhost:8080/v1", "k", "qwen"));
        assert_eq!((main.context_window, main.slots, s.parallel_agents), (344064, 2, 2));
        assert_eq!(s.permission_mode, "auto");
        assert_eq!(s.endpoint(RoleName::Subagent).model, "qwen");
        let embed = s.endpoint(RoleName::Embed);
        assert_eq!((embed.base_url.as_str(), embed.model.as_str()), ("http://localhost:8081/v1", "emb"));
        let summary = s.endpoint(RoleName::Summary);
        assert_eq!((summary.model.as_str(), summary.thinking, summary.temperature), ("qwen", Some(false), Some(0.2)));
        assert_eq!(s.endpoint(RoleName::Title).model, "", "titres par le modèle : désactivés par défaut");
        // Et ça se relit tel quel une fois enregistré dans le nouveau format.
        let again = Settings::from_json(serde_json::to_value(&s).unwrap());
        assert_eq!(again.servers.len(), 2);
    }

    #[test]
    fn large_windows_are_managed_as_the_useful_context() {
        // Réglages enregistrés avant le contexte utile : la valeur par défaut s'applique.
        let mut s = Settings::from_json(serde_json::json!({ "servers": [{ "context_window": 344064, "slots": 2 }] }));
        let main = s.endpoint(RoleName::Main);
        assert_eq!((main.context_window, main.budget_window), (344064, DEFAULT_USEFUL_CONTEXT));
        // Une petite fenêtre n'est pas agrandie.
        assert_eq!(s.budget_window(16384), 16384);
        // 0 = toute la fenêtre ; jamais sous 8k.
        s.useful_context = 0;
        assert_eq!(s.endpoint(RoleName::Main).budget_window, 344064);
        s.useful_context = 1000;
        assert_eq!(s.budget_window(344064), 8192);
    }
}
