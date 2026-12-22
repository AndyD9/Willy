//! Agents externes : des CLI (Claude Code, Codex, OpenCode…) qui mènent une session
//! à la place de la boucle de Willy, dans un terminal, avec le compte auquel l'utilisateur s'est
//! connecté (jamais par l'API). Voir docs/PLAN-agents-externes.md.
//!
//! Ici : les préréglages, la recherche des programmes, la commande lancée, et le suivi des CLI
//! en route (`Runs` : sortie rejouée au retour sur la session, statut pour la barre latérale).

use crate::agent::{say, Ctx};
use crate::room::desk::{self, Seat, TOKEN_VAR};
use crate::rounds::{By, Cue};
use crate::terminal::Program;
use crate::types::{AgentEvent, Draft, ExternalAgent, Message};
use anyhow::{anyhow, Result};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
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
pub mod relay;
mod reply;
pub mod rpc;
#[cfg(test)]
mod shown;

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

/// Extensions essayées pour trouver un programme (sous Windows, npm installe des `.cmd`).
const EXTENSIONS: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ".bat", ""] } else { &[""] };

/// Cherche `command` dans les dossiers donnés, avec chacune des extensions. Un chemin (avec un
/// séparateur) est pris tel quel.
fn find_in(command: &str, dirs: impl Iterator<Item = PathBuf>, extensions: &[&str]) -> Option<PathBuf> {
    let with_ext = |base: &Path| {
        extensions.iter().map(|ext| PathBuf::from(format!("{}{ext}", base.display()))).find(|p| p.is_file())
    };
    if command.contains(['/', '\\']) {
        return with_ext(Path::new(command));
    }
    dirs.filter(|d| !d.as_os_str().is_empty()).find_map(|dir| with_ext(&dir.join(command)))
}

/// Le programme d'un agent, s'il est installé et complet : celui du PATH, sinon celui qu'une app
/// embarque (`bundled`).
pub fn find(command: &str) -> Option<PathBuf> {
    complete_or_bundled(command, in_path(command))
}

fn complete_or_bundled(command: &str, from_path: Option<PathBuf>) -> Option<PathBuf> {
    from_path.filter(|p| !incomplete_npm_codex(p)).or_else(|| bundled(command))
}

fn in_path(command: &str) -> Option<PathBuf> {
    find_in(command, std::env::split_paths(&user_path()), EXTENSIONS)
}

/// Chemin, dans une app, d'un CLI qu'elle installe hors du PATH : l'app ChatGPT embarque Codex.
const BUNDLED: &[(&str, &str)] = &[("codex", "ChatGPT.app/Contents/Resources/codex-cli/bin/codex")];

/// Le CLI qu'une app embarque, dans /Applications ou ~/Applications (macOS).
fn bundled(command: &str) -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let roots = [Some(PathBuf::from("/Applications")), crate::tools::home_dir().map(|h| h.join("Applications"))];
    bundled_in(command, roots.into_iter().flatten())
}

fn bundled_in(command: &str, roots: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    let (_, rel) = BUNDLED.iter().find(|(name, _)| *name == command)?;
    roots.map(|root| root.join(rel)).find(|p| p.is_file())
}

/// Codex installé par npm sans son programme natif (installation ou mise à jour interrompue) :
/// son lanceur `@openai/codex/bin/codex.js` est là mais échoue aussitôt (« spawn … ENOENT »). Le
/// programme natif est dans `vendor/<cible>/bin/` (`vendor/<cible>/codex/` jusqu'à la 0.116), chez le
/// paquet ou chez son paquet de plateforme `@openai/codex-<os>-<arch>`, imbriqué ou à côté.
fn incomplete_npm_codex(path: &Path) -> bool {
    let Ok(real) = path.canonicalize() else { return false };
    let Some(pkg) = real.parent().and_then(Path::parent) else { return false };
    if real.file_name().is_none_or(|n| n != "codex.js") || !pkg.ends_with("@openai/codex") {
        return false;
    }
    let platform_vendors = |dir: PathBuf| {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("codex-"))
            .map(|e| e.path().join("vendor"))
    };
    let mut vendors = std::iter::once(pkg.join("vendor"))
        .chain(platform_vendors(pkg.join("node_modules/@openai")))
        .chain(pkg.parent().map(Path::to_path_buf).into_iter().flat_map(platform_vendors));
    !vendors.any(|vendor| {
        std::fs::read_dir(vendor).into_iter().flatten().flatten().any(|target| {
            let target = target.path();
            ["bin", "codex"].iter().any(|dir| ["codex", "codex.exe"].iter().any(|exe| target.join(dir).join(exe).is_file()))
        })
    })
}

/// Le PATH du terminal de l'utilisateur. Une app lancée du Dock ou du Finder n'a qu'un PATH
/// minimal : on demande le sien au shell de connexion, une fois.
#[cfg(not(windows))]
pub fn user_path() -> String {
    static PATH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PATH.get_or_init(|| shell_path().unwrap_or_else(|| std::env::var("PATH").unwrap_or_default())).clone()
}

/// Le PATH du poste, à jour : celui que Windows donnerait à un programme lancé maintenant. Un
/// programme garde le PATH de son lancement ; sans cela, un CLI installé pendant que Willy tourne
/// (Claude Code, Codex, Node…) resterait introuvable jusqu'à sa relance. Le PATH de Willy est
/// remplacé au passage : les commandes, terminaux et connecteurs lancés ensuite en héritent.
#[cfg(windows)]
pub fn user_path() -> String {
    let current = std::env::var("PATH").unwrap_or_default();
    let Some(fresh) = registry_path() else { return current };
    let merged = merge_paths(&fresh, &current, ';');
    if merged != current {
        // SAFETY : sous Windows, changer l'environnement est sûr même avec d'autres fils
        // (documentation de `std::env::set_var`).
        unsafe { std::env::set_var("PATH", &merged) };
    }
    merged
}

/// Remet à jour le PATH de Willy avant de lancer un programme (voir `user_path`). Ailleurs que
/// sous Windows, rien : le PATH du shell de connexion est passé à chaque lancement.
pub fn refresh_path() {
    #[cfg(windows)]
    user_path();
}

/// Le PATH tel que Windows le compose pour un nouveau programme : celui du système, puis celui
/// de l'utilisateur, avec leurs variables (`%USERPROFILE%`…) remplacées.
#[cfg(windows)]
fn registry_path() -> Option<String> {
    use winreg::{RegKey, enums::*};
    let read = |root, key: &str| RegKey::predef(root).open_subkey(key).and_then(|k| k.get_value::<String, _>("Path")).ok();
    let parts: Vec<String> = [
        read(HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment"),
        read(HKEY_CURRENT_USER, "Environment"),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| expand_vars(&parts.join(";"), |name| std::env::var(name).ok()))
}

/// Remplace les `%NOM%` par leur valeur ; un nom inconnu reste tel quel, comme sous Windows.
#[cfg_attr(not(windows), allow(dead_code))]
fn expand_vars(text: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => {
                let name = &after[..end];
                match lookup(name) {
                    Some(value) => out.push_str(&value),
                    None => out.push_str(&rest[start..start + end + 2]),
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Le PATH à jour (`fresh`) d'abord, puis ce que le PATH actuel avait en plus (ajouté par le
/// programme qui a lancé Willy). Sans doublon ni dossier vide ; les dossiers se comparent sans la
/// casse ni le séparateur final, comme sous Windows.
#[cfg_attr(not(windows), allow(dead_code))]
fn merge_paths(fresh: &str, current: &str, sep: char) -> String {
    let key = |dir: &str| dir.trim_end_matches(['\\', '/']).to_lowercase();
    let mut seen = std::collections::HashSet::new();
    fresh
        .split(sep)
        .chain(current.split(sep))
        .map(str::trim)
        .filter(|dir| !dir.is_empty() && seen.insert(key(dir)))
        .collect::<Vec<_>>()
        .join(&sep.to_string())
}

/// Demande son PATH au shell de l'utilisateur (voir `terminal::RUN_SCRIPT`). Le shell peut
/// écrire autre chose en démarrant : la valeur est prise entre deux marques. None s'il ne
/// répond pas en 5 secondes.
#[cfg(not(windows))]
fn shell_path() -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    const START: &str = "__willy_path_start__";
    const END: &str = "__willy_path_end__";
    let mut child = Command::new(crate::terminal::user_shell())
        .args(crate::terminal::RUN_SCRIPT)
        .arg(format!("printf '{START}%s{END}' \"$PATH\""))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        let _ = tx.send(text);
    });
    let text = rx.recv_timeout(Duration::from_secs(5));
    if text.is_err() {
        let _ = child.kill();
    }
    let _ = child.wait();
    let text = text.ok()?;
    let value = text.split(START).nth(1)?.split(END).next()?;
    (!value.is_empty()).then(|| value.to_string())
}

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

// ---------- statut ----------

/// Ce que fait le CLI, deviné d'après sa sortie.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// De la sortie dans les dernières secondes.
    Working,
    /// Plus de sortie, ou il a sonné : il attend l'utilisateur.
    Waiting,
    Exited,
}

/// Silence après lequel un CLI qui écrivait est considéré comme en attente.
const QUIET: Duration = Duration::from_secs(3);
/// Une sortie qui suit une frappe d'aussi près est son écho, pas du travail.
const ECHO: Duration = Duration::from_millis(200);

/// Où en est la lecture d'une séquence d'échappement : un BEL qui termine une séquence OSC
/// (titre de fenêtre…) n'est pas une sonnerie.
#[derive(Clone, Copy, PartialEq)]
enum Parse {
    Text,
    Escape,
    Osc,
    OscEscape,
}

/// Suit le statut d'un CLI d'après ce qu'il écrit et ce qu'on lui tape. Heuristique : un CLI qui
/// anime son écran en attendant reste « working ».
pub struct Tracker {
    status: Status,
    last_output: Instant,
    last_input: Option<Instant>,
    parse: Parse,
}

impl Tracker {
    pub fn new(now: Instant) -> Self {
        Tracker { status: Status::Working, last_output: now, last_input: None, parse: Parse::Text }
    }

    pub fn status(&self) -> Status {
        self.status
    }

    fn set(&mut self, status: Status) -> Option<Status> {
        (self.status != status).then(|| {
            self.status = status;
            status
        })
    }

    /// L'utilisateur a tapé quelque chose.
    pub fn input(&mut self, now: Instant) {
        self.last_input = Some(now);
    }

    /// Le CLI a écrit. Renvoie le nouveau statut s'il a changé.
    pub fn output(&mut self, bytes: &[u8], now: Instant) -> Option<Status> {
        let mut bell = false;
        for &b in bytes {
            self.parse = match (self.parse, b) {
                (Parse::Text, 0x07) => {
                    bell = true;
                    Parse::Text
                }
                (Parse::Text, 0x1b) => Parse::Escape,
                (Parse::Escape, b']') => Parse::Osc,
                (Parse::Escape, _) => Parse::Text,
                (Parse::Osc, 0x07) => Parse::Text,
                (Parse::Osc, 0x1b) => Parse::OscEscape,
                (Parse::OscEscape, b'\\') => Parse::Text,
                (Parse::OscEscape, _) => Parse::Osc,
                (state, _) => state,
            };
        }
        if bell {
            return self.set(Status::Waiting);
        }
        if self.last_input.is_some_and(|t| now.duration_since(t) < ECHO) {
            return None;
        }
        self.last_output = now;
        self.set(Status::Working)
    }

    /// Le temps passe : un CLI qui n'écrit plus attend.
    pub fn tick(&mut self, now: Instant) -> Option<Status> {
        if self.status == Status::Working && now.duration_since(self.last_output) >= QUIET {
            return self.set(Status::Waiting);
        }
        None
    }
}

// ---------- CLI en route ----------

/// Derniers octets de sortie gardés par CLI, rejoués quand l'interface revient sur la session.
const REPLAY_BYTES: usize = 200 * 1024;

struct Run {
    term_id: String,
    replay: VecDeque<u8>,
    tracker: Tracker,
}

/// Ce que l'interface reçoit en revenant sur une session dont le CLI tourne.
pub struct Attached {
    pub term_id: String,
    pub replay: Vec<u8>,
    pub status: Status,
}

/// Les CLI en route, un par session. Le terminal d'un agent est lié à sa session, pas à
/// l'écran : il continue quand on change de session, et s'arrête avec elle.
#[derive(Default)]
pub struct Runs {
    map: Mutex<HashMap<String, Run>>,
}

impl Runs {
    /// Enregistre le CLI de la session avant de le lancer, pour ne rien perdre de sa sortie.
    /// Renvoie le terminal qu'il remplace, à fermer.
    pub fn start(&self, session_id: &str, term_id: &str) -> Option<String> {
        let run = Run { term_id: term_id.into(), replay: VecDeque::new(), tracker: Tracker::new(Instant::now()) };
        self.map.lock().unwrap().insert(session_id.into(), run).map(|old| old.term_id)
    }

    pub fn attach(&self, session_id: &str) -> Option<Attached> {
        let map = self.map.lock().unwrap();
        let run = map.get(session_id)?;
        Some(Attached {
            term_id: run.term_id.clone(),
            replay: run.replay.iter().copied().collect(),
            status: run.tracker.status(),
        })
    }

    /// Sortie du terminal `term_id` de la session. Renvoie le nouveau statut s'il a changé.
    pub fn output(&self, session_id: &str, term_id: &str, bytes: &[u8]) -> Option<Status> {
        let mut map = self.map.lock().unwrap();
        let run = map.get_mut(session_id).filter(|r| r.term_id == term_id)?;
        run.replay.extend(bytes);
        let extra = run.replay.len().saturating_sub(REPLAY_BYTES);
        run.replay.drain(..extra);
        run.tracker.output(bytes, Instant::now())
    }

    /// L'utilisateur a tapé dans le terminal `term_id` (s'il est celui d'un agent).
    pub fn input(&self, term_id: &str) {
        if let Some(run) = self.map.lock().unwrap().values_mut().find(|r| r.term_id == term_id) {
            run.tracker.input(Instant::now());
        }
    }

    /// Statuts qui ont changé avec le temps : (session, statut).
    pub fn tick(&self) -> Vec<(String, Status)> {
        let now = Instant::now();
        let mut map = self.map.lock().unwrap();
        map.iter_mut().filter_map(|(id, run)| run.tracker.tick(now).map(|s| (id.clone(), s))).collect()
    }

    /// Le terminal `term_id` s'est terminé. Renvoie true si c'était bien le CLI de la session
    /// (et pas un ancien, remplacé depuis).
    pub fn exited(&self, session_id: &str, term_id: &str) -> bool {
        let mut map = self.map.lock().unwrap();
        if map.get(session_id).is_some_and(|r| r.term_id == term_id) {
            map.remove(session_id);
            return true;
        }
        false
    }

    /// Le CLI de la session tourne-t-il dans un terminal ?
    pub fn has(&self, session_id: &str) -> bool {
        self.map.lock().unwrap().contains_key(session_id)
    }

    /// Oublie le CLI de la session (supprimée, ou reprise dans le fil). Renvoie son terminal, à fermer.
    pub fn remove(&self, session_id: &str) -> Option<String> {
        self.map.lock().unwrap().remove(session_id).map(|r| r.term_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    #[test]
    fn expands_windows_variables_and_keeps_unknown_ones() {
        let lookup = |name: &str| (name == "USERPROFILE").then(|| r"C:\Users\andy".to_string());
        assert_eq!(expand_vars(r"%USERPROFILE%\.local\bin;%NOPE%\bin", lookup), r"C:\Users\andy\.local\bin;%NOPE%\bin");
        assert_eq!(expand_vars("100% sûr", lookup), "100% sûr");
        assert_eq!(expand_vars("%%;%", lookup), "%%;%");
    }

    #[test]
    fn fresh_path_comes_first_and_keeps_what_willy_was_given() {
        let fresh = r"C:\Windows;C:\Users\andy\AppData\Roaming\npm;;C:\Users\andy\.local\bin";
        let current = r"C:\WINDOWS\;C:\Tools;C:\Users\andy\AppData\Roaming\npm";
        assert_eq!(
            merge_paths(fresh, current, ';'),
            r"C:\Windows;C:\Users\andy\AppData\Roaming\npm;C:\Users\andy\.local\bin;C:\Tools"
        );
        assert_eq!(merge_paths(current, current, ';'), current, "rien de nouveau : le PATH ne change pas");
    }

    #[test]
    fn finds_programs_in_the_path_with_windows_extensions() {
        let (a, b) = (temp_dir(), temp_dir());
        std::fs::write(b.join("claude"), "").unwrap();
        std::fs::write(b.join("codex.cmd"), "").unwrap();
        std::fs::create_dir(b.join("gemini")).unwrap();
        let dirs = || vec![PathBuf::new(), a.clone(), b.clone()].into_iter();
        let windows = [".exe", ".cmd", ".bat", ""];
        assert_eq!(find_in("claude", dirs(), &[""]), Some(b.join("claude")));
        assert_eq!(find_in("codex", dirs(), &[""]), None, "sans extension, codex.cmd ne compte pas");
        assert_eq!(find_in("codex", dirs(), &windows), Some(b.join("codex.cmd")));
        assert_eq!(find_in("gemini", dirs(), &windows), None, "un dossier n'est pas un programme");
        assert_eq!(find_in("opencode", dirs(), &windows), None);
        // Un chemin est pris tel quel, sans chercher dans le PATH.
        let full = b.join("claude");
        assert_eq!(find_in(full.to_str().unwrap(), std::iter::empty(), &[""]), Some(full));
        for d in [a, b] {
            std::fs::remove_dir_all(d).ok();
        }
    }

    #[test]
    fn an_npm_codex_without_its_native_program_is_incomplete() {
        let root = temp_dir();
        let pkg = root.join("lib/node_modules/@openai/codex");
        std::fs::create_dir_all(pkg.join("bin")).unwrap();
        std::fs::write(pkg.join("bin/codex.js"), "").unwrap();
        let platform = pkg.join("node_modules/@openai/codex-darwin-arm64/vendor/aarch64-apple-darwin");
        std::fs::create_dir_all(platform.join("path")).unwrap();
        std::fs::write(platform.join("path/rg"), "").unwrap();
        #[cfg(unix)]
        let launcher = {
            let link = root.join("codex");
            std::os::unix::fs::symlink(pkg.join("bin/codex.js"), &link).unwrap();
            link
        };
        #[cfg(not(unix))]
        let launcher = pkg.join("bin/codex.js");
        assert!(incomplete_npm_codex(&launcher), "seul rg est là");
        std::fs::create_dir_all(platform.join("bin")).unwrap();
        std::fs::write(platform.join("bin/codex"), "").unwrap();
        assert!(!incomplete_npm_codex(&launcher));
        // Rangement d'avant la 0.117.
        std::fs::remove_dir_all(platform.join("bin")).unwrap();
        std::fs::create_dir_all(platform.join("codex")).unwrap();
        std::fs::write(platform.join("codex/codex"), "").unwrap();
        assert!(!incomplete_npm_codex(&launcher));
        // Paquet de plateforme à côté du paquet, et non dedans.
        std::fs::remove_dir_all(pkg.join("node_modules")).unwrap();
        assert!(incomplete_npm_codex(&launcher));
        let beside = root.join("lib/node_modules/@openai/codex-darwin-arm64/vendor/aarch64-apple-darwin/codex");
        std::fs::create_dir_all(&beside).unwrap();
        std::fs::write(beside.join("codex"), "").unwrap();
        assert!(!incomplete_npm_codex(&launcher));
        // Un autre programme n'est jamais concerné.
        std::fs::write(root.join("claude"), "").unwrap();
        assert!(!incomplete_npm_codex(&root.join("claude")));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn codex_can_come_from_the_chatgpt_app() {
        let (empty, apps) = (temp_dir(), temp_dir());
        let inside = apps.join("ChatGPT.app/Contents/Resources/codex-cli/bin");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::write(inside.join("codex"), "").unwrap();
        let roots = || vec![empty.clone(), apps.clone()].into_iter();
        assert_eq!(bundled_in("codex", roots()), Some(inside.join("codex")));
        assert_eq!(bundled_in("claude", roots()), None);
        assert_eq!(bundled_in("codex", std::iter::once(empty.clone())), None);
        for d in [empty, apps] {
            std::fs::remove_dir_all(d).ok();
        }
    }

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

    #[test]
    fn status_follows_output_silence_and_bell() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut t = Tracker::new(t0);
        assert_eq!(t.status(), Status::Working, "au lancement, il travaille");
        assert_eq!(t.output(b"bonjour", at(100)), None);
        assert_eq!(t.tick(at(2000)), None, "moins de 3 s de silence");
        assert_eq!(t.tick(at(3100)), Some(Status::Waiting));
        assert_eq!(t.tick(at(9000)), None, "déjà en attente");
        assert_eq!(t.output(b"je reprends", at(9100)), Some(Status::Working));
        // Il sonne : il attend, tout de suite.
        assert_eq!(t.output(b"fini\x07", at(9200)), Some(Status::Waiting));
        assert_eq!(t.output(b"encore", at(9300)), Some(Status::Working));
    }

    #[test]
    fn a_bell_that_ends_a_title_sequence_is_not_a_bell() {
        let t0 = Instant::now();
        let mut t = Tracker::new(t0);
        assert_eq!(t.output(b"\x1b]0;titre de la fenetre\x07suite", t0), None);
        assert_eq!(t.status(), Status::Working);
        // La séquence peut être coupée entre deux lectures, et se terminer par ESC \.
        assert_eq!(t.output(b"\x1b]0;tit", t0), None);
        assert_eq!(t.output(b"re\x07", t0), None);
        assert_eq!(t.output(b"\x1b]8;;lien\x1b\\texte", t0), None);
        assert_eq!(t.status(), Status::Working);
        assert_eq!(t.output(b"\x07", t0), Some(Status::Waiting), "un vrai BEL, hors séquence");
    }

    /// Où que tombe la coupure entre deux lectures, même au milieu d'une séquence ou d'un caractère, le
    /// BEL du titre n'est pas une sonnerie et le dernier en est une.
    #[test]
    fn a_bell_is_heard_however_the_output_is_cut() {
        let t0 = Instant::now();
        let output = "\x1b]0;tâche\x07\x1b[1mje travaille…\x1b]8;;lien\x1b\\\x07".as_bytes();
        for size in 1..=output.len() {
            let mut t = Tracker::new(t0);
            let seen: Vec<Status> = output.chunks(size).filter_map(|part| t.output(part, t0)).collect();
            assert_eq!(seen, [Status::Waiting], "lu par {size} octets");
        }
    }

    #[test]
    fn typing_does_not_count_as_work() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut t = Tracker::new(t0);
        assert_eq!(t.tick(at(3000)), Some(Status::Waiting));
        // Écho d'une frappe : toujours en attente.
        t.input(at(4000));
        assert_eq!(t.output(b"a", at(4010)), None);
        assert_eq!(t.status(), Status::Waiting);
        // Entrée, puis la réponse arrive : il travaille.
        t.input(at(5000));
        assert_eq!(t.output(b"\r\n", at(5005)), None);
        assert_eq!(t.output(b"je regarde", at(5400)), Some(Status::Working));
    }

    /// Un faux agent dans un vrai terminal : il écrit, sonne, puis sort.
    #[cfg(not(windows))]
    #[test]
    fn a_fake_agent_writes_rings_then_exits() {
        use crate::terminal::{new_id, Spawn, Terminals};
        use std::sync::{mpsc, Arc};
        let dir = temp_dir();
        let program = Program {
            program: "sh".into(),
            args: vec!["-c".into(), "printf 'je travaille'; sleep 0.5; printf '\\a'; sleep 0.5".into()],
            unset: vec![],
        };
        let (terms, runs) = (Terminals::default(), Arc::new(Runs::default()));
        let id = new_id();
        runs.start("s", &id);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = mpsc::channel();
        let (out_runs, out_seen, out_id) = (runs.clone(), seen.clone(), id.clone());
        terms
            .open(
                &id,
                Spawn { cwd: &dir, cols: 80, rows: 24, program: Some(&program) },
                move |bytes| out_seen.lock().unwrap().extend(out_runs.output("s", &out_id, bytes)),
                move || {
                    let _ = tx.send(());
                },
            )
            .unwrap();
        rx.recv_timeout(Duration::from_secs(20)).expect("le faux agent aurait dû se terminer");
        let replay = String::from_utf8_lossy(&runs.attach("s").unwrap().replay).to_string();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.last(), Some(&Status::Waiting), "il a sonné : il attend. Statuts : {seen:?}, sortie : {replay:?}");
        assert!(replay.contains("je travaille"), "{replay}");
        assert!(runs.exited("s", &id));
        assert!(runs.attach("s").is_none());
        terms.close(&id);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn runs_replay_output_and_ignore_a_replaced_terminal() {
        let runs = Runs::default();
        assert!(runs.attach("s").is_none());
        assert_eq!(runs.start("s", "t1"), None);
        runs.output("s", "t1", b"abc");
        runs.output("s", "t1", b"def");
        let a = runs.attach("s").unwrap();
        assert_eq!((a.term_id.as_str(), a.replay.as_slice(), a.status), ("t1", &b"abcdef"[..], Status::Working));
        // Relancé : l'ancien terminal est à fermer, sa sortie tardive et sa fin ne comptent plus.
        assert_eq!(runs.start("s", "t2").as_deref(), Some("t1"));
        runs.output("s", "t1", b"vieux");
        assert!(!runs.exited("s", "t1"));
        assert!(runs.attach("s").unwrap().replay.is_empty());
        // Le tampon garde la fin de la sortie.
        runs.output("s", "t2", &vec![b'x'; REPLAY_BYTES]);
        runs.output("s", "t2", b"fin");
        let replay = runs.attach("s").unwrap().replay;
        assert_eq!(replay.len(), REPLAY_BYTES);
        assert!(replay.ends_with(b"xfin"));
        assert!(runs.exited("s", "t2"));
        assert!(runs.attach("s").is_none());
        assert_eq!(runs.start("s", "t3"), None);
        assert_eq!(runs.remove("s").as_deref(), Some("t3"));
    }
}
