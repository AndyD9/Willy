//! Agents externes : des CLI (Claude Code, Codex, OpenCode…) qui mènent une session
//! à la place de la boucle de Willy, dans un terminal, avec le compte auquel l'utilisateur s'est
//! connecté (jamais par l'API). Voir docs/PLAN-agents-externes.md.
//!
//! Ici : les préréglages, la commande lancée, et ce que partagent les routes d'un tour dans le fil. La
//! recherche des programmes est dans `programs.rs`, le suivi des CLI en route dans `runs.rs`.

use crate::agent::{say, Ctx};
use crate::room::desk::{self, Seat, TOKEN_VAR};
use crate::rounds::{By, Cue};
use crate::terminal::Program;
use crate::types::{AgentEvent, Draft, ExternalAgent, Message};
use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use tokio::io::AsyncReadExt;
use tokio::process::{ChildStderr, Command};
use tokio::task::JoinHandle;

/// Variables qui feraient passer un CLI par l'API (facturée à l'usage) au lieu de l'abonnement.
pub const API_KEY_VARS: [&str; 5] =
    ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "OPENAI_API_KEY", "GEMINI_API_KEY", "GOOGLE_API_KEY"];

/// Dans les arguments d'un agent : remplacé par l'id de la conversation (un UUID).
const SESSION: &str = "{session}";

pub mod acp;
pub mod chat;
pub mod codex;
#[cfg(all(test, unix))]
mod fake;
mod programs;
pub mod relay;
mod reply;
pub mod rpc;
mod runs;
#[cfg(test)]
mod shown;

pub use programs::{find, refresh_path};
// Hors d'ici, seule la recherche du navigateur sous Linux s'en sert.
#[cfg(not(any(target_os = "macos", windows)))]
pub use programs::user_path;
pub use runs::{Runs, Status};
use programs::{complete_or_bundled, in_path};

fn preset(id: &str, name: &str, args: &[&str], resume_args: &[&str]) -> ExternalAgent {
    let list = |a: &[&str]| a.iter().map(|x| x.to_string()).collect();
    ExternalAgent {
        id: id.into(),
        name: name.into(),
        command: id.into(),
        args: list(args),
        resume_args: list(resume_args),
        keep_api_keys: false,
        chat: String::new(),
        chat_args: vec![],
    }
}

/// Les CLI que Willy connaît. Claude Code reçoit l'id de sa conversation : elle se
/// reprend sans se mélanger avec celles des autres sessions du même dossier. Les autres
/// reprennent la dernière conversation du dossier.
pub fn presets() -> Vec<ExternalAgent> {
    vec![
        ExternalAgent {
            chat: chat::CLAUDE.into(),
            ..preset("claude", "Claude Code", &["--session-id", SESSION], &["--resume", SESSION])
        },
        ExternalAgent {
            chat: codex::CODEX.into(),
            chat_args: vec!["app-server".into()],
            ..preset("codex", "Codex", &[], &["resume", "--last"])
        },
        preset("opencode", "OpenCode", &[], &["--continue"]),
    ]
}

/// Gemini CLI, qui répondait dans le fil par ACP. Il n'est plus proposé : Google en a coupé l'accès aux
/// abonnements personnels et l'interdit par une app tierce. Les sessions qu'il a menées gardent
/// leur bot (voir `store/members.rs`).
pub const RETIRED: &str = "gemini";

/// La commande qui lance l'agent dans la session : une nouvelle conversation, ou la reprise de
/// `conversation` (`resume`). `before` : arguments placés avant ceux de l'agent.
pub fn program(agent: &ExternalAgent, conversation: &str, resume: bool) -> Result<Program> {
    program_with(agent, conversation, resume, &[])
}

pub fn program_with(agent: &ExternalAgent, conversation: &str, resume: bool, before: &[String]) -> Result<Program> {
    let own = if resume { &agent.resume_args } else { &agent.args };
    let args = before.iter().chain(own).cloned();
    launch(agent, args.map(|a| a.replace(SESSION, conversation)).collect())
}

/// Le terminal de l'agent, sur la conversation que son bot tient dans le fil. Codex choisit l'id de la
/// sienne : ses arguments ordinaires, qui reprennent la dernière du dossier, pourraient en ouvrir une autre.
pub fn same_conversation(agent: &ExternalAgent, conversation: &str) -> Result<Program> {
    if agent.chat == codex::CODEX {
        return launch(agent, vec!["resume".into(), conversation.into()]);
    }
    program(agent, conversation, true)
}

/// Willy donne à l'agent l'id de sa conversation : il la reprend par cet id, dans le fil comme dans
/// son terminal. Les autres reprennent la dernière du dossier (voir `same_conversation` pour Codex).
pub fn takes_conversation(agent: &ExternalAgent) -> bool {
    agent.args.iter().any(|a| a.contains(SESSION))
}

/// Le programme de l'agent lancé pour converser dans le fil sur une connexion gardée ouverte (`rpc.rs`).
pub fn chat_program(agent: &ExternalAgent) -> Result<Program> {
    launch(agent, agent.chat_args.clone())
}

/// Willy peut lui demander un modèle dans le fil (`Bot::cli_model`) ; les agents ACP gardent le leur.
pub fn picks_model(agent: &ExternalAgent) -> bool {
    [codex::CODEX, chat::CLAUDE].contains(&agent.chat.as_str())
}

/// Les modèles qu'on peut demander à cet agent dans le fil ; vide s'il ne laisse pas choisir.
pub async fn models(agent: &ExternalAgent) -> Result<Vec<String>> {
    match agent.chat.as_str() {
        codex::CODEX => codex::models(agent).await,
        chat::CLAUDE => Ok(chat::MODELS.map(String::from).to_vec()),
        _ => Ok(vec![]),
    }
}

/// Un tour dans le fil de la session, par le protocole de l'agent.
pub async fn chat_turn(ctx: Ctx, agent: ExternalAgent, cue: Cue) {
    match agent.chat.as_str() {
        acp::ACP => acp::run_turn(ctx, agent, cue).await,
        codex::CODEX => codex::run_turn(ctx, agent, cue).await,
        _ => chat::run_turn(ctx, agent, cue).await,
    }
}

/// Ce qu'un bot en CLI reçoit après ce qu'il a manqué.
enum Words {
    /// Un message tel qu'il le reçoit, de l'utilisateur ou de ce superviseur.
    Message { text: String, origin: Option<String> },
    /// C'est à lui de parler sans que personne vienne d'écrire.
    Turn(By),
}

/// Ce qui ouvre le tour d'un bot en CLI.
struct Opening {
    /// La session avant ce tour.
    history: Vec<Message>,
    words: Words,
    /// Le dernier message de la session qu'il connaîtra une fois ceci envoyé.
    said: i64,
}

/// Enregistre le message de l'utilisateur, s'il y en a un, et retient ce qui le précède.
fn open(ctx: &Ctx, cue: Cue) -> Result<Opening> {
    let store = &ctx.state.store;
    let history = store.history(&ctx.session_id)?;
    let (Draft { text, attachments, sent_id }, origin) = match cue {
        Cue::Message { draft, origin } => (draft, origin),
        Cue::Turn { by } => {
            let said = history.iter().filter_map(|m| m.db_id).max().unwrap_or(0);
            return Ok(Opening { history, words: Words::Turn(by), said });
        }
    };
    let words = Words::Message { text: prompt_text(&text, &attachments), origin: origin.clone() };
    let user = Message { role: "user".into(), content: text, attachments, origin, ..Default::default() };
    let said = say(ctx, &user, sent_id)?;
    if user.origin.is_none() {
        crate::rounds::tell_absent(ctx, &user.content);
    }
    store.maybe_set_title(&ctx.session_id, &user.content, &user.attachments)?;
    Ok(Opening { history, words, said })
}

impl Opening {
    /// Ce qui part au CLI : ce qu'il a manqué depuis `seen`, sa place dans la conversation, puis le
    /// message. Seul ce dernier est enregistré.
    fn prompt(&self, ctx: &Ctx, seen: Option<i64>) -> (String, Option<relay::Relay>) {
        let relay = relay::relay(&ctx.settings, &self.history, seen);
        let mut parts: Vec<String> = relay.iter().map(|r| r.text.trim_end().to_string()).collect();
        let session = ctx.state.store.session(&ctx.session_id).ok();
        parts.extend(session.and_then(|s| crate::rounds::situation(&ctx.settings, &s, &ctx.bot, ctx.writes)));
        parts.extend(crate::rounds::exhausted(ctx).map(String::from));
        parts.push(match &self.words {
            Words::Message { text, origin: None } if parts.is_empty() => text.clone(),
            Words::Message { text, origin: None } => format!("The user's message:\n\n{text}"),
            Words::Message { text, origin: Some(by) } => format!("[Willy] {by} supervises this session for the user, and writes:\n\n{text}"),
            Words::Turn(by) => crate::rounds::opens(ctx, by),
        });
        (parts.join("\n\n"), relay)
    }
}

/// Le message tel que le CLI le reçoit : les pièces jointes sont des chemins qu'il lit lui-même.
fn prompt_text(text: &str, attachments: &[String]) -> String {
    if attachments.is_empty() {
        return text.to_string();
    }
    let files = format!("Attached files and folders (read them first): {}", attachments.join(", "));
    // Des fichiers sans un mot : le CLI les lit, puis demande quoi en faire.
    if text.trim().is_empty() { files } else { format!("{text}\n\n{files}") }
}

/// Le message de l'utilisateur est parti chez le bot du tour, avec ce qu'il avait manqué : il connaît
/// la session jusqu'ici. Ses réponses suivent, notées une à une par `record_own`.
fn told(ctx: &Ctx, message: i64) -> Result<()> {
    ctx.state.store.set_seen(&ctx.session_id, &ctx.bot, message)
}

/// Enregistre et annonce un message de l'agent CLI, qui le connaît forcément.
fn record_own(ctx: &Ctx, parent: Option<&str>, message: &Message, event: AgentEvent) -> Result<()> {
    let id = ctx.record(parent, message, event)?;
    if parent.is_none() { told(ctx, id) } else { Ok(()) }
}

/// Le dossier de la session, tel que Willy le connaît et tel que le système le résout : un CLI donne
/// des chemins absolus, sous l'une ou l'autre forme.
fn roots(root: &Path) -> Vec<PathBuf> {
    let resolved = root.canonicalize().ok().filter(|real| real != root);
    std::iter::once(root.to_path_buf()).chain(resolved).collect()
}

/// Un chemin donné par un agent CLI (absolu, le plus souvent), relatif au dossier de la session
/// quand il s'y trouve (`roots`).
pub(crate) fn relative_to(roots: &[PathBuf], raw: &str) -> String {
    match roots.iter().find_map(|root| Path::new(raw).strip_prefix(root).ok()) {
        Some(rel) if rel.as_os_str().is_empty() => ".".to_string(),
        Some(rel) => rel.to_string_lossy().to_string(),
        None => raw.to_string(),
    }
}

/// Le processus d'un CLI qui converse avec Willy, lancé comme dans le terminal de l'utilisateur ; tué
/// quand il est lâché. `seat` : dans un salon, de quoi proposer une session.
fn command(program: &Program, root: &Path, seat: Option<&Seat>) -> Command {
    let argv = crate::terminal::argv(program);
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..]).current_dir(root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    for key in &program.unset {
        cmd.env_remove(key);
    }
    if let Some(seat) = seat {
        cmd.env(TOKEN_VAR, &seat.token);
    }
    cmd
}

/// L'outil que Willy prête à un bot dans un salon garde le nom qu'il a pour tous ; les autres le leur.
fn own_tool(name: String) -> String {
    desk::own_name(&name).map(String::from).unwrap_or(name)
}

/// Ce que Willy garde de ce qu'un CLI écrit hors protocole, pour dire pourquoi il s'est arrêté ; et ce
/// qu'il en montre.
const KEPT_BYTES: usize = 16_000;
const SHOWN_CHARS: usize = 600;
/// Tailles maximales d'un résultat d'outil gardé pour l'affichage, et du détail d'une demande d'accord.
const RESULT_CHARS: usize = 20_000;
const DETAIL_CHARS: usize = 4_000;

/// La fin de ce qu'un CLI a écrit avant de s'arrêter.
fn last_words(said: &str) -> &str {
    let said = said.trim();
    said.char_indices().rev().nth(SHOWN_CHARS - 1).map_or(said, |(i, _)| &said[i..])
}

/// Lit la sortie d'erreur au fur et à mesure (un sous-processus du CLI peut la garder ouverte
/// après lui) et en garde la fin : un agent qui reste ouvert écrit longtemps avant de s'arrêter.
fn collect(mut stderr: ChildStderr) -> (Arc<Mutex<Vec<u8>>>, JoinHandle<()>) {
    let kept: Arc<Mutex<Vec<u8>>> = Arc::default();
    let sink = kept.clone();
    let reading = tokio::spawn(async move {
        let mut chunk = [0u8; 4096];
        while let Ok(n @ 1..) = stderr.read(&mut chunk).await {
            let mut all = sink.lock().unwrap();
            all.extend_from_slice(&chunk[..n]);
            let excess = all.len().saturating_sub(KEPT_BYTES);
            all.drain(..excess);
        }
    });
    (kept, reading)
}

fn launch(agent: &ExternalAgent, args: Vec<String>) -> Result<Program> {
    let from_path = in_path(&agent.command);
    let found = complete_or_bundled(&agent.command, from_path.clone()).ok_or_else(|| match &from_path {
        Some(p) => anyhow!(
            "{} est installé mais incomplet (« {} » : il lui manque son programme). Réinstalle-le, ou installe l'app ChatGPT, qui en embarque un.",
            agent.name,
            p.display()
        ),
        None => anyhow!("{} est introuvable : le programme « {} » n'est pas dans ton PATH.", agent.name, agent.command),
    })?;
    Ok(Program {
        // Le nom tel quel quand c'est celui du PATH : le shell de connexion le trouve. Sinon (sous
        // Windows, où un `.cmd` ne se lance pas par son nom seul, ou pris dans une app), le chemin.
        program: if cfg!(windows) || from_path.as_ref() != Some(&found) {
            found.to_string_lossy().to_string()
        } else {
            agent.command.clone()
        },
        args,
        unset: if agent.keep_api_keys { vec![] } else { API_KEY_VARS.iter().map(|k| k.to_string()).collect() },
    })
}

/// Titre d'une session dont on ne voit que le terminal de l'agent : son nom, et la branche si elle
/// est isolée. (Une session en chat prend pour titre son premier message, comme les autres.)
pub fn session_title(agent: &ExternalAgent, branch: Option<&str>) -> String {
    match branch {
        Some(b) => format!("{} · {b}", agent.name),
        None => agent.name.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_resume_their_own_conversation() {
        let all = presets();
        assert_eq!(all.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["claude", "codex", "opencode"]);
        assert!(all.iter().all(|a| !a.keep_api_keys && !a.resume_args.is_empty()));
    }

    /// Un agent dont le programme existe : `sh` partout sauf sous Windows.
    #[cfg(not(windows))]
    #[test]
    fn the_program_gets_the_session_id_and_loses_the_api_keys() {
        let mut agent = preset("x", "Agent X", &["--session-id", SESSION], &["--resume", SESSION]);
        agent.command = "sh".into();
        let fresh = program(&agent, "1234", false).unwrap();
        assert_eq!((fresh.program.as_str(), fresh.args.as_slice()), ("sh", &["--session-id".to_string(), "1234".into()][..]));
        assert_eq!(fresh.unset, API_KEY_VARS);
        assert_eq!(program(&agent, "1234", true).unwrap().args, ["--resume", "1234"]);
        // Codex reprend la conversation de son bot, pas la dernière du dossier.
        assert_eq!(same_conversation(&agent, "1234").unwrap().args, ["--resume", "1234"]);
        let codex = ExternalAgent { chat: codex::CODEX.into(), resume_args: vec!["resume".into(), "--last".into()], ..agent.clone() };
        assert_eq!(same_conversation(&codex, "1234").unwrap().args, ["resume", "1234"]);
        agent.keep_api_keys = true;
        assert!(program(&agent, "1234", false).unwrap().unset.is_empty());
        agent.command = "willy-programme-qui-n-existe-pas".into();
        let err = program(&agent, "1234", false).unwrap_err().to_string();
        assert!(err.contains("Agent X est introuvable"), "{err}");
    }

    #[test]
    fn titles_name_the_agent_and_the_branch() {
        let agent = &presets()[0];
        assert_eq!(session_title(agent, None), "Claude Code");
        assert_eq!(session_title(agent, Some("willy/1a2b")), "Claude Code · willy/1a2b");
    }
}
