//! Conversation avec Claude Code sans terminal, dans le fil de la session, comme le « Chat UI »
//! d'Orca : c'est toujours le CLI de l'utilisateur qui travaille (son abonnement, pas l'API), mais
//! Willy lui parle en JSON et affiche ses réponses, ses appels d'outils et ses demandes
//! d'autorisation avec les mêmes cartes que pour le modèle local.
//!
//! Un processus par tour : `claude -p --input-format stream-json --output-format stream-json`,
//! avec `--session-id` puis `--resume` sur l'id de la conversation du bot (`store/members.rs`). La
//! même conversation se reprend donc aussi dans le terminal (`agents.rs`).
//!
//! - `translate.rs` : un événement JSON du CLI → ce que Willy en fait ;
//! - `converse` : le processus, l'arrêt, les demandes d'autorisation (`can_use_tool`).

use crate::agent::{Ctx, always_allowed, ask_permission_for, in_reply};
use crate::app_id;
use crate::room::desk;
use crate::rounds::Cue;
use crate::types::*;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::sync::LazyLock;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, Command};
use tokio::time::Instant;

mod translate;

use translate::{Ask, Step, Translator};

/// Valeur de `ExternalAgent::chat` pour le protocole de Claude Code.
pub const CLAUDE: &str = "claude";
/// Les modèles à proposer : Claude Code ne donne pas de liste, il comprend ces noms courts, qui
/// suivent ses nouvelles versions.
pub const MODELS: [&str; 3] = ["opus", "sonnet", "haiku"];

/// Outils retirés au CLI dans ce mode :
/// - `AskUserQuestion` : ses questions à choix n'ont pas d'écran ici, il les pose en texte ;
/// - ceux du serveur MCP de l'app (`claude mcp add … willy`, voir `supervise/`) et de ses sœurs
///   installées à côté (`app_id`), s'ils sont déclarés chez l'utilisateur : l'agent que l'app
///   lance ne la pilote pas.
static DISALLOWED_TOOLS: LazyLock<String> = LazyLock::new(|| {
    let servers = std::iter::once(&app_id::MCP_NAME).chain(app_id::SIBLING_MCP_NAMES);
    std::iter::once("AskUserQuestion".to_string()).chain(servers.map(|n| format!("mcp__{n}"))).collect::<Vec<_>>().join(",")
});
/// Tout ce que reçoit un bot sans clavier : de quoi lire le dossier et le web.
const READING_TOOLS: [&str; 5] = ["Read", "Grep", "Glob", "WebFetch", "WebSearch"];
/// Temps laissé à la sortie d'erreur pour se fermer une fois le CLI terminé.
const STDERR_GRACE: Duration = Duration::from_millis(500);
/// Après une demande d'arrêt, temps laissé au CLI pour conclure avant de le tuer.
const STOP_GRACE: Duration = Duration::from_secs(3);

/// Un tour : la réponse du CLI dans le fil.
pub async fn run_turn(ctx: Ctx, agent: ExternalAgent, cue: Cue) {
    in_reply(&ctx, turn(&ctx, &agent, cue)).await
}

async fn turn(ctx: &Ctx, agent: &ExternalAgent, cue: Cue) -> Result<()> {
    let opening = super::open(ctx, cue)?;
    // La conversation existe-t-elle déjà côté CLI ? Willy le note, mais c'est le CLI qui sait (elle a
    // pu s'ouvrir dans son terminal, ou se perdre) : s'il n'est pas d'accord, on recommence une fois
    // dans l'autre sens.
    let memory = ctx.state.store.memory(&ctx.session_id, &ctx.bot)?;
    let mut resume = memory.conversation.is_some();
    let mut seen = memory.seen;
    let conversation = memory.conversation.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let mut announced = None;
    for _ in 0..2 {
        // La session a pu avancer sans lui : il en reçoit le compte rendu avant le message.
        let (prompt, relay) = opening.prompt(ctx, seen);
        let talk = Talk { prompt, conversation: &conversation, resume, asked: opening.said };
        if let Some(relay) = relay.as_ref().filter(|r| announced != Some(r.messages)) {
            super::relay::announce(ctx, relay);
            announced = Some(relay.messages);
        }
        if converse(ctx, agent, &talk).await? == Outcome::Done {
            return Ok(());
        }
        resume = !resume;
        // Une conversation neuve ne se souvient de rien.
        seen = seen.filter(|_| resume);
    }
    bail!("{} n'a pas pu ouvrir la conversation de cette session.", agent.name)
}

/// Ce qu'un tour envoie au CLI, et dans quelle conversation.
struct Talk<'a> {
    prompt: String,
    conversation: &'a str,
    /// La reprendre, au lieu de l'ouvrir.
    resume: bool,
    /// Id du dernier message de la session que le CLI connaît une fois ceci envoyé.
    asked: i64,
}

/// Mode d'autorisation de Claude Code pour celui de la session Willy. Quand son mode lui dit de
/// demander, le CLI demande à Willy (`can_use_tool`), qui affiche la question dans le fil.
fn permission_mode(willy_mode: &str) -> &'static str {
    match willy_mode {
        "auto" => "acceptEdits",
        "full" | "yolo" => "bypassPermissions",
        // Les versions récentes l'appellent « manual » et acceptent encore ce nom, seul connu des autres.
        _ => "default",
    }
}

// ---------- processus ----------

#[derive(Debug, PartialEq)]
enum Outcome {
    Done,
    /// Le CLI a refusé d'ouvrir la conversation de cette façon (`--resume` d'une conversation
    /// qu'il ne connaît pas, ou `--session-id` d'une conversation qui existe) : essayer l'autre.
    WrongStart,
}

/// Ce que le CLI écrit quand il refuse d'ouvrir la conversation (relevé sur Claude Code 2.1).
fn is_wrong_start(said: &str) -> bool {
    said.contains("No conversation found") || said.contains("is already in use")
}

/// Un CLI mort ferme son entrée : la suite de sa sortie le dira, et sa sortie d'erreur pourquoi. Un
/// envoi manqué n'est donc pas une erreur ici.
async fn send(stdin: &mut ChildStdin, value: Value) {
    if stdin.write_all(format!("{value}\n").as_bytes()).await.is_ok() {
        let _ = stdin.flush().await;
    }
}

/// La commande d'un tour : le CLI en mode JSON, lancé comme dans le terminal de l'utilisateur.
async fn command(ctx: &Ctx, agent: &ExternalAgent, conversation: &str, resume: bool) -> Result<Command> {
    let bot = ctx.settings.known_bot(&ctx.bot)?;
    let reading = READING_TOOLS.join(",");
    let seat = desk::seat(ctx).await?;
    // Le CLI met lui-même le jeton à la place de son nom : il n'est pas dans ses arguments.
    let servers = seat.as_ref().map(|seat| {
        let headers = json!({ "Authorization": format!("Bearer ${{{}}}", desk::TOKEN_VAR) });
        json!({ "mcpServers": { desk::SERVER: { "type": "http", "url": seat.url, "headers": headers } } }).to_string()
    });
    // Sans clavier, le mode de la session ne compte pas : le CLI demande tout, voir `decide`.
    let mode = if ctx.writes { permission_mode(&crate::agent::permission_mode(ctx)) } else { "default" };
    let mut introduction = bot.introduction();
    if cfg!(windows) {
        // Un CLI en `.cmd` passe par cmd.exe, qui coupe un argument à la fin de sa ligne.
        introduction = introduction.replace('\n', " ");
    }
    let mut before = vec![
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        // Les demandes d'autorisation arrivent sur la sortie, et Willy y répond sur l'entrée.
        "--permission-prompt-tool",
        "stdio",
        "--permission-mode",
        mode,
        "--disallowedTools",
        DISALLOWED_TOOLS.as_str(),
        "--append-system-prompt",
        &introduction,
    ];
    if !ctx.writes {
        // Les autres outils n'existent pas pour lui, ni les serveurs MCP de l'utilisateur.
        before.extend(["--tools", &reading, "--strict-mcp-config"]);
    }
    if let Some(servers) = &servers {
        before.extend(["--mcp-config", servers]);
    }
    if let Some(model) = bot.cli_model() {
        before.extend(["--model", model]);
    }
    let before: Vec<String> = before.into_iter().map(String::from).collect();
    let (found, conversation) = (agent.clone(), conversation.to_string());
    // Trouver le programme peut interroger le shell de connexion : hors du fil asynchrone.
    let program = tokio::task::spawn_blocking(move || super::program_with(&found, &conversation, resume, &before)).await??;
    Ok(super::command(&program, &ctx.root, seat.as_ref()))
}

/// Applique une étape du traducteur. Renvoie le résultat du tour quand c'est la dernière.
async fn apply(ctx: &Ctx, talk: &Talk<'_>, stdin: &mut ChildStdin, step: Step) -> Result<Option<Result<(), String>>> {
    match step {
        Step::Started => {
            ctx.state.store.set_conversation(&ctx.session_id, &ctx.bot, talk.conversation)?;
            super::told(ctx, talk.asked)?;
        }
        Step::Emit(parent, event) => ctx.emit(parent.as_deref(), event),
        Step::Keep(pictures) => {
            crate::images::keep(&ctx.state.data_dir, &ctx.session_id, &pictures);
        }
        Step::Store(parent, message, event) => super::record_own(ctx, parent.as_deref(), &message, event)?,
        Step::Plan(items) => {
            ctx.state.store.set_plan(&ctx.session_id, &items)?;
            ctx.emit(None, AgentEvent::Plan { items });
        }
        Step::Ask(ask) => {
            let response = decide(ctx, &ask).await;
            send(stdin, control_response(&ask.request_id, response)).await;
        }
        Step::Unsupported(request_id) => {
            let error = json!({ "subtype": "error", "request_id": request_id, "error": "not supported by Willy" });
            send(stdin, json!({ "type": "control_response", "response": error })).await;
        }
        Step::Finished(result) => return Ok(Some(result)),
    }
    Ok(None)
}

/// Lance le CLI pour un tour, lui envoie le message et suit sa réponse jusqu'au résultat.
async fn converse(ctx: &Ctx, agent: &ExternalAgent, talk: &Talk<'_>) -> Result<Outcome> {
    let mut command = command(ctx, agent, talk.conversation, talk.resume).await?;
    let mut child = command.spawn().map_err(|e| anyhow!("impossible de lancer {} : {e}", agent.name))?;
    let mut stdin = child.stdin.take().ok_or_else(|| anyhow!("entrée du CLI indisponible"))?;
    let stdout = child.stdout.take().ok_or_else(|| anyhow!("sortie du CLI indisponible"))?;
    let (errors, mut reading) = super::collect(child.stderr.take().ok_or_else(|| anyhow!("sortie d'erreur du CLI indisponible"))?);
    send(&mut stdin, json!({ "type": "user", "message": { "role": "user", "content": talk.prompt } })).await;

    let mut lines = BufReader::new(stdout).lines();
    let mut translator = Translator::new(&ctx.root, &agent.name);
    let mut stop_by: Option<Instant> = None;
    // Ce qui n'est pas du JSON : un message du shell de connexion, ou une erreur du CLI.
    let mut noise = String::new();
    let answered = async {
        loop {
            let line = tokio::select! {
                line = lines.next_line() => line?,
                _ = ctx.cancel.cancelled(), if stop_by.is_none() => {
                    stop_by = Some(Instant::now() + STOP_GRACE);
                    let interrupt = json!({ "type": "control_request", "request_id": "willy-stop", "request": { "subtype": "interrupt" } });
                    send(&mut stdin, interrupt).await;
                    continue;
                }
                _ = tokio::time::sleep_until(stop_by.unwrap_or_else(Instant::now)), if stop_by.is_some() => return Ok(None),
            };
            let Some(line) = line else { return Ok(None) };
            let Ok(event) = serde_json::from_str::<Value>(&line) else {
                if noise.len() < super::KEPT_BYTES {
                    noise.push_str(&line);
                    noise.push('\n');
                }
                continue;
            };
            let mut finished = None;
            for step in translator.read(&event) {
                finished = apply(ctx, talk, &mut stdin, step).await?.or(finished);
            }
            if finished.is_some() {
                return Ok(finished);
            }
        }
    };
    let answered: Result<Option<Result<(), String>>> = answered.await;
    if !matches!(answered, Ok(Some(Ok(())))) {
        for step in translator.finish() {
            apply(ctx, talk, &mut stdin, step).await?;
        }
    }
    // Entrée fermée : le CLI se termine. S'il traîne (ou s'il a été arrêté), on le tue.
    drop(stdin);
    if tokio::time::timeout(STOP_GRACE, child.wait()).await.is_err() {
        let _ = child.kill().await;
    }
    // Sa sortie d'erreur peut rester ouverte : on prend ce qui est arrivé.
    let _ = tokio::time::timeout(STDERR_GRACE, &mut reading).await;
    reading.abort();
    let said = format!("{noise}{}", String::from_utf8_lossy(&errors.lock().unwrap()));
    if ctx.cancel.is_cancelled() {
        bail!("interrompu");
    }
    if !translator.started && is_wrong_start(&said) {
        return Ok(Outcome::WrongStart);
    }
    match answered? {
        Some(Ok(())) => Ok(Outcome::Done),
        Some(Err(message)) => bail!(message),
        None => {
            bail!("{} s'est arrêté sans répondre. {}", agent.name, super::last_words(&said))
        }
    }
}

/// Réponse à une demande d'autorisation du CLI : l'outil déjà autorisé « toujours » passe, sinon
/// la question est posée dans le fil (à l'utilisateur, et au superviseur s'il y en a un).
async fn decide(ctx: &Ctx, ask: &Ask) -> Value {
    // Les outils du salon ont leurs propres bornes (voir `room::call`).
    if desk::own_name(&ask.own_name).is_some() && ctx.in_room() {
        return json!({ "behavior": "allow", "updatedInput": ask.input });
    }
    // Ses outils sont déjà limités à la lecture ; un CLI qui en aurait gardé d'autres ne s'en sert pas.
    if !ctx.writes && !READING_TOOLS.contains(&ask.own_name.as_str()) {
        return json!({ "behavior": "deny", "message": "Another bot holds the keyboard in this conversation: you can only read." });
    }
    // Claude Code écrit lui-même, où il veut : le chemin d'origine dit où.
    let written = match ask.tool.as_str() {
        "write_file" | "edit_file" => ask.input["file_path"].as_str().map(|p| ctx.root.join(p)),
        _ => None,
    };
    let verdict = if always_allowed(ctx, &ask.tool, written.as_deref()) {
        Ok(())
    } else {
        ask_permission_for(
            ctx,
            ask.parent.as_deref(),
            ask.call.clone(),
            &ask.tool,
            ask.title.clone(),
            ask.detail.clone(),
            written.as_deref(),
        )
        .await
    };
    match verdict {
        Ok(()) => json!({ "behavior": "allow", "updatedInput": ask.input }),
        Err(reason) => json!({ "behavior": "deny", "message": format!("{reason:#}") }),
    }
}

fn control_response(request_id: &str, response: Value) -> Value {
    json!({ "type": "control_response", "response": { "subtype": "success", "request_id": request_id, "response": response } })
}

#[cfg(test)]
mod tests;
