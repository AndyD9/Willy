//! Faux agents CLI pour les tests des routes qui tiennent une connexion (`acp.rs`, `codex.rs`) : un
//! script shell qui parle leur protocole, une session qu'il mène, et ce que le fil en montre.

use super::reply::Step;
use crate::agent::Ctx;
use crate::state::{AppState, Verdict};
use crate::store::Store;
use crate::types::*;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub fn kind(event: &AgentEvent) -> String {
    match event {
        AgentEvent::TextDelta { text } => format!("text {text}"),
        AgentEvent::ReasoningDelta { text } => format!("reasoning {text}"),
        AgentEvent::AssistantEnd => "end".into(),
        AgentEvent::ToolCall { name, arguments, .. } => format!("call {name} {arguments}"),
        AgentEvent::ToolResult { content, is_error, .. } => format!("result {is_error} {content}"),
        AgentEvent::Notice { message } => format!("notice {message}"),
        AgentEvent::Error { message } => format!("Error {message}"),
        AgentEvent::UserMessage { text, .. } => format!("user {text}"),
        other => format!("{other:?}"),
    }
}

pub fn shown(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .flat_map(|s| match s {
            Step::Keep(pictures) => vec![format!("keep {}", pictures.len())],
            Step::Emit(event) => vec![kind(event)],
            Step::Store(m, event) => {
                let calls: String = m.tool_calls.iter().map(|c| format!("[{}]", c.name)).collect();
                vec![format!("store {} {}{calls}", m.role, m.content), kind(event)]
            }
            Step::Plan(items) => vec![format!("plan {}", items.iter().map(|i| format!("{}:{}", i.content, i.status)).collect::<Vec<_>>().join(","))],
        })
        .collect()
}

pub struct Fixture {
    pub dir: PathBuf,
    pub state: Arc<AppState>,
    pub agent: ExternalAgent,
    pub session: String,
    pub events: Arc<Mutex<Vec<EventEnvelope>>>,
}

impl Fixture {
    /// `script` : le faux CLI, en shell ; `chat` et `args` : sa route et ce qui la lance ; `prompt` :
    /// son premier scénario.
    pub fn new(script: &str, chat: &str, args: &[&str], prompt: &str) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        let tools = dir.join("outils");
        std::fs::create_dir_all(&tools).unwrap();
        let cli = tools.join("faux-cli");
        std::fs::write(&cli, script).unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        let agent = ExternalAgent {
            id: "faux".into(),
            name: "Faux CLI".into(),
            command: cli.to_string_lossy().into(),
            chat: chat.into(),
            chat_args: args.iter().map(|a| a.to_string()).collect(),
            ..Default::default()
        };
        let store = Store::open(&dir.join("t.db")).unwrap();
        let mut settings = test_settings();
        settings.agents.push(agent.clone());
        settings.bots.push(crate::bots::Bot::for_agent(&agent));
        settings.permission_mode = "manual".into();
        store.save_settings(&settings).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let session = store.create_session(&project.id).unwrap();
        store.choose_only(&session.id, "faux").unwrap();
        let f = Fixture { dir, state: Arc::new(AppState::new(store, std::env::temp_dir())), agent, session: session.id, events: Arc::default() };
        f.plays(prompt);
        f
    }

    /// Le scénario joué à la prochaine demande.
    pub fn plays(&self, prompt: &str) {
        std::fs::write(self.dir.join("outils/prompt.sh"), prompt).unwrap();
    }

    pub fn ctx(&self) -> Ctx {
        let sink = self.events.clone();
        Ctx {
            emitter: Arc::new(move |e| sink.lock().unwrap().push(e)),
            state: self.state.clone(),
            session_id: self.session.clone(),
            bot: self.state.store.session(&self.session).unwrap().lead.unwrap(),
            writes: true,
            root: self.dir.clone(),
            settings: self.state.store.settings().unwrap(),
            cancel: CancellationToken::new(),
        }
    }

    pub async fn turn(&self, text: &str) {
        super::chat_turn(self.ctx(), self.agent.clone(), text.into()).await
    }

    pub fn seen(&self) -> Vec<String> {
        self.events.lock().unwrap().iter().map(|e| kind(&e.event)).collect()
    }

    pub fn log(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join("outils").join(name)).unwrap_or_default()
    }

    /// Les demandes reçues par l'agent, dans l'ordre : leur méthode.
    pub fn methods(&self) -> Vec<String> {
        self.log("heard.log")
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter_map(|m| m["method"].as_str().map(String::from))
            .collect()
    }

    /// Les messages reçus qui portent cette méthode.
    pub fn heard(&self, method: &str) -> Vec<Value> {
        self.log("heard.log").lines().filter_map(|l| serde_json::from_str(l).ok()).filter(|m: &Value| m["method"] == method).collect()
    }

    pub fn stored(&self) -> Vec<String> {
        let all = self.state.store.all_messages(&self.session).unwrap();
        assert!(all.iter().all(|m| m.message.bot.as_deref() == (m.message.role != "user").then_some("faux")), "chaque réponse porte son auteur");
        all.iter()
            .map(|m| format!("{} {}{}", m.message.role, m.message.content, m.message.tool_calls.first().map_or(String::new(), |c| format!("[{}]", c.name))))
            .collect()
    }

    /// Répond à la prochaine demande d'autorisation, comme le ferait l'utilisateur.
    pub fn answer(&self, verdict: Verdict) -> tokio::task::JoinHandle<()> {
        let state = self.state.clone();
        tokio::spawn(async move {
            loop {
                let asked = state.pending.lock().unwrap().drain().next();
                if let Some((_, tx)) = asked {
                    let _ = tx.send(crate::state::Decision::from_user(verdict));
                    return;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.state.connections.close(&self.session, None);
        std::fs::remove_dir_all(&self.dir).ok();
    }
}
