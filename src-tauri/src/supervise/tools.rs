//! Les outils `willy_*` du serveur MCP. Descriptions et réponses en anglais : elles sont lues
//! par le modèle de l'agent CLI qui pilote, quel qu'il soit.

use super::journal::{self, Entry};
use crate::state::{AppState, Decision};
use crate::{runner, tools as wtools, worktree};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

/// Entrées renvoyées par `willy_wait` sans `since` (on prend la session en cours de route).
const RECENT_ENTRIES: usize = 30;
const MAX_WAIT_SECS: u64 = 50;
/// Modes que le superviseur peut choisir : pas `yolo`, qui reste une décision de l'utilisateur.
const MODES: [&str; 3] = ["manual", "auto", "full"];

fn check_mode(mode: &str) -> Result<()> {
    if !MODES.contains(&mode) {
        bail!("unknown mode: {mode} (manual, auto or full)");
    }
    Ok(())
}

pub fn list() -> Value {
    let session = json!({"type": "string", "description": "Session id (from willy_start or willy_sessions)."});
    json!([
        {
            "name": "willy_projects",
            "description": "List the projects known to Willy (id, name, folder).",
            "inputSchema": {"type": "object", "properties": {}},
        },
        {
            "name": "willy_sessions",
            "description": "List the sessions of a project, newest first, with their status (idle, running, waiting_permission).",
            "inputSchema": {"type": "object", "properties": {"project": {"type": "string", "description": "Project id or name."}}, "required": ["project"]},
        },
        {
            "name": "willy_start",
            "description": "Create a session in a project and start the model on a task. By default the session works in \
                its own git worktree and branch, and file edits are allowed while shell commands need approval (yours or the \
                user's). Keep the task short and precise: files to look at, what to change, how to know it is done. Then follow \
                it with willy_wait.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project": {"type": "string", "description": "Project id or name."},
                    "task": {"type": "string", "description": "What the model should do."},
                    "isolated": {"type": "boolean", "description": "Work in a separate git worktree (default: true in a git repository)."},
                    "mode": {"type": "string", "enum": MODES, "description": "manual: every edit and command needs approval; auto (default): edits allowed, commands need approval; full: everything allowed."},
                },
                "required": ["project", "task"],
            },
        },
        {
            "name": "willy_wait",
            "description": "Wait for what the model does next and return it, condensed (its messages, tool calls with \
                diffs for edits, results, plan, permission requests). Returns as soon as a permission request arrives or the \
                turn ends, otherwise after `timeout` seconds. Pass the `next` value from the previous call as `since` to get \
                only new events.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session": session,
                    "since": {"type": "integer", "description": "Event number to start from (the `next` of the previous call). Omit to get the most recent events."},
                    "timeout": {"type": "integer", "description": "Seconds to wait for news, 1 to 50 (default 30)."},
                    "reasoning": {"type": "boolean", "description": "Also return the model's reasoning (default false)."},
                },
                "required": ["session"],
            },
        },
        {
            "name": "willy_send",
            "description": "Send a message to the model. If it is idle, this starts a new turn. If it is working, the \
                message is slipped in before its next step: use it to correct course early (wrong file, loop, unrequested \
                refactor, deleted test).",
            "inputSchema": {"type": "object", "properties": {"session": session, "message": {"type": "string"}}, "required": ["session", "message"]},
        },
        {
            "name": "willy_permission",
            "description": "Answer a permission request of the model. allow: this once; always: this tool for the rest \
                of the session; deny: refuse. When you deny, give a reason: the model receives it and adapts. The user \
                may answer first in the app.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session": session,
                    "request_id": {"type": "string"},
                    "decision": {"type": "string", "enum": ["allow", "always", "deny"]},
                    "reason": {"type": "string", "description": "Why you deny, or what to do instead."},
                },
                "required": ["session", "request_id", "decision"],
            },
        },
        {
            "name": "willy_cancel",
            "description": "Stop the current turn of the model.",
            "inputSchema": {"type": "object", "properties": {"session": session}, "required": ["session"]},
        },
        {
            "name": "willy_rewind",
            "description": "Remove the last message sent to the model and everything after it, to rephrase it with \
                willy_send. Files it changed are not restored. Only when the session is idle.",
            "inputSchema": {"type": "object", "properties": {"session": session}, "required": ["session"]},
        },
        {
            "name": "willy_changes",
            "description": "Files changed by the session since it started (its branch, uncommitted work and new files), \
                with the diff.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session": session,
                    "diff": {"type": "boolean", "description": "Include the diff (default true)."},
                    "max_lines": {"type": "integer", "description": "Diff lines at most (default 300)."},
                },
                "required": ["session"],
            },
        },
        {
            "name": "willy_read",
            "description": "Read the session history (messages of the main agent), in pages. Useful to catch up on a session \
                you did not start.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session": session,
                    "from": {"type": "integer", "description": "First message (default 0)."},
                    "limit": {"type": "integer", "description": "Messages per page (default 40)."},
                },
                "required": ["session"],
            },
        },
        {
            "name": "willy_set_mode",
            "description": "Change what the model may do without approval in this session: manual, auto or full.",
            "inputSchema": {
                "type": "object",
                "properties": {"session": session, "mode": {"type": "string", "enum": MODES}},
                "required": ["session", "mode"],
            },
        },
        {
            "name": "willy_skip_step",
            "description": "Skip a step of the plan Willy is running step by step (index from 0), before it starts.",
            "inputSchema": {
                "type": "object",
                "properties": {"session": session, "index": {"type": "integer"}},
                "required": ["session", "index"],
            },
        },
    ])
}

pub async fn call(state: &Arc<AppState>, client: &str, name: &str, args: &Value) -> Result<String> {
    match name {
        "willy_projects" => projects(state),
        "willy_sessions" => sessions(state, args),
        "willy_start" => start(state, client, args).await,
        "willy_wait" => wait(state, client, args).await,
        "willy_send" => {
            let id = claim(state, client, args)?;
            let message = str_arg(args, "message")?;
            runner::model_lead(state, &id, &state.store.session_settings(&id)?)?;
            if runner::supervisor_message(state, &id, message.to_string())? {
                Ok("Sent: the model started a new turn. Follow it with willy_wait.".into())
            } else {
                Ok("Queued: the model will see it before its next step.".into())
            }
        }
        "willy_permission" => permission(state, client, args),
        "willy_cancel" => {
            runner::cancel(state, &claim(state, client, args)?);
            Ok("Stop requested.".into())
        }
        "willy_rewind" => rewind(state, client, args),
        "willy_changes" => changes(state, &claim(state, client, args)?, args).await,
        "willy_read" => read(state, &claim(state, client, args)?, args),
        "willy_set_mode" => {
            let id = claim(state, client, args)?;
            let mode = str_arg(args, "mode")?;
            check_mode(mode)?;
            state.store.pin_session_mode(&id, mode)?;
            state.signal("sessions", &state.store.session(&id)?.project_id);
            Ok(format!("Mode set to {mode}."))
        }
        "willy_skip_step" => {
            let id = claim(state, client, args)?;
            let index = args["index"].as_u64().ok_or_else(|| anyhow!("missing argument: index"))? as usize;
            state.session(&id, |s| s.skipped.insert(index));
            Ok(format!("Step {index} will be skipped if it has not started yet."))
        }
        other => bail!("unknown tool: {other}"),
    }
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args[key].as_str().filter(|s| !s.trim().is_empty()).ok_or_else(|| anyhow!("missing argument: {key}"))
}

/// Vérifie que le superviseur peut agir sur la session et l'en marque comme pilote.
fn claim(state: &Arc<AppState>, client: &str, args: &Value) -> Result<String> {
    let id = str_arg(args, "session")?.to_string();
    let session = state.store.session(&id).map_err(|_| anyhow!("unknown session: {id}"))?;
    if session.room {
        bail!("this is the project's room, where the user talks with their bots: start a session with willy_start");
    }
    if session.supervision_off {
        bail!("the user took this session back in the app: you can no longer act on it");
    }
    if session.supervisor.as_deref() != Some(client) {
        state.store.set_supervisor(&id, client)?;
        super::emit_supervision(state, &id, client.to_string(), true);
        state.signal("sessions", &session.project_id);
    }
    Ok(id)
}

pub fn status(state: &AppState, id: &str) -> &'static str {
    if !state.feed.asks(id).is_empty() {
        "waiting_permission"
    } else if state.session(id, |s| s.is_busy()) {
        "running"
    } else {
        "idle"
    }
}

fn find_project(state: &AppState, key: &str) -> Result<crate::types::Project> {
    let projects = state.store.projects()?;
    projects
        .iter()
        .find(|p| p.id == key)
        .or_else(|| projects.iter().find(|p| p.name.eq_ignore_ascii_case(key) || p.path == key))
        .cloned()
        .ok_or_else(|| anyhow!("unknown project: {key}. Use willy_projects."))
}

fn projects(state: &AppState) -> Result<String> {
    let projects = state.store.projects()?;
    if projects.is_empty() {
        return Ok("No project yet: the user must add one in the Willy app.".into());
    }
    // Une session sans dossier a le sien à elle seule : on n'y en lance pas d'autre.
    let note = |p: &crate::types::Project| if p.loose { " (session without a folder: no other session can start in it)" } else { "" };
    Ok(projects.iter().map(|p| format!("{} — {}{} — {}", p.id, p.name, note(p), p.path)).collect::<Vec<_>>().join("\n"))
}

fn sessions(state: &AppState, args: &Value) -> Result<String> {
    let project = find_project(state, str_arg(args, "project")?)?;
    // Le salon se tient entre l'utilisateur et ses bots.
    let sessions: Vec<_> = state.store.sessions(&project.id)?.into_iter().filter(|s| !s.room).collect();
    if sessions.is_empty() {
        return Ok("No session in this project.".into());
    }
    let mut out = String::new();
    for s in sessions {
        let branch = s.branch.map(|b| format!(" — branch {b}")).unwrap_or_default();
        let _ = writeln!(out, "{} — {} — {}{branch}", s.id, s.title, status(state, &s.id));
    }
    Ok(out)
}

async fn start(state: &Arc<AppState>, client: &str, args: &Value) -> Result<String> {
    let project = find_project(state, str_arg(args, "project")?)?;
    let task = str_arg(args, "task")?.to_string();
    let mode = args["mode"].as_str().unwrap_or("auto");
    check_mode(mode)?;
    let isolated = args["isolated"].as_bool().unwrap_or(project.is_git);
    let session = runner::create_session(state, &project.id, isolated).await?;
    // Un superviseur ne pilote que la boucle de Willy.
    state.store.choose_only(&session.id, &state.store.settings()?.model_bot().id)?;
    // De cette session seulement : le mode des suivantes reste celui que l'utilisateur a choisi.
    state.store.pin_session_mode(&session.id, mode)?;
    let id = session.id.clone();
    claim(state, client, &json!({"session": id}))?;
    state.signal("sessions", &project.id);
    runner::supervisor_message(state, &id, task)?;
    let place = match (&session.branch, &session.worktree) {
        (Some(b), Some(w)) => format!("on branch {b}, in worktree {w}"),
        _ => format!("in the project folder {}", project.path),
    };
    Ok(format!(
        "Session {id} started {place}, mode {mode}. Follow it with willy_wait (session: \"{id}\"). The user sees it live \
         in the Willy app."
    ))
}

async fn wait(state: &Arc<AppState>, client: &str, args: &Value) -> Result<String> {
    let id = claim(state, client, args)?;
    let since = args["since"].as_u64();
    let reasoning = args["reasoning"].as_bool().unwrap_or(false);
    let timeout = args["timeout"].as_u64().unwrap_or(30).clamp(1, MAX_WAIT_SECS);
    let deadline = Instant::now() + Duration::from_secs(timeout);
    loop {
        // Inscrit avant de lire le journal : un événement arrivé entre les deux réveille quand même.
        let notified = state.journal.changed.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        let (entries, next) = match since {
            Some(s) => state.journal.since(&id, s),
            None => {
                let (all, next) = state.journal.since(&id, 0);
                (all[all.len().saturating_sub(RECENT_ENTRIES)..].to_vec(), next)
            }
        };
        let decisive = entries.iter().any(Entry::is_decisive) || !state.feed.asks(&id).is_empty();
        let done = decisive || since.is_none() || !state.is_running(&id) || Instant::now() >= deadline;
        if done {
            return Ok(wait_report(state, &id, &entries, next, reasoning));
        }
        if tokio::time::timeout_at(deadline, notified).await.is_err() {
            let (entries, next) = state.journal.since(&id, since.unwrap_or(0));
            return Ok(wait_report(state, &id, &entries, next, reasoning));
        }
    }
}

fn wait_report(state: &AppState, id: &str, entries: &[Entry], next: u64, reasoning: bool) -> String {
    let mut out = format!("status: {} — next: {next}\n", status(state, id));
    let settings = state.store.settings().unwrap_or_default();
    let body = journal::render(entries, reasoning, |bot| settings.bot_name(bot).to_string());
    out.push_str(if body.is_empty() { "(nothing new)\n" } else { &body });
    let pending = state.feed.asks(id);
    if !pending.is_empty() {
        let _ = writeln!(out, "Waiting for an answer (willy_permission): {}", pending.join(", "));
    }
    out
}

fn permission(state: &Arc<AppState>, client: &str, args: &Value) -> Result<String> {
    let id = claim(state, client, args)?;
    let request_id = str_arg(args, "request_id")?;
    let said = str_arg(args, "decision")?;
    let Ok(verdict) = serde_json::from_value(said.into()) else {
        bail!("unknown decision: {said} (allow, always or deny)");
    };
    if !state.feed.asks(&id).iter().any(|r| r == request_id) {
        bail!("no pending request {request_id} in this session (already answered, or the turn ended)");
    }
    let reason = args["reason"].as_str().map(str::to_string);
    if !state.answer(request_id, Decision { verdict, reason, by: Some(client.to_string()) }) {
        bail!("request {request_id} was already answered");
    }
    Ok(format!("Answered: {said}."))
}

fn rewind(state: &Arc<AppState>, client: &str, args: &Value) -> Result<String> {
    let id = claim(state, client, args)?;
    if state.is_running(&id) {
        bail!("the model is still working: stop it with willy_cancel first");
    }
    let last = state
        .store
        .all_messages(&id)?
        .into_iter()
        .rev()
        .find(|m| m.parent.is_none() && m.message.role == "user" && m.message.is_summary.is_none())
        .ok_or_else(|| anyhow!("no message to remove"))?;
    let Some(removed) = state.store.rewind_user(&id, 0, &last.message.content)? else {
        bail!("nothing was removed");
    };
    crate::checkpoint::discard_since(&state.data_dir, &id, removed.db_id.unwrap_or(i64::MAX));
    state.rewound(&id);
    Ok(format!(
        "Removed the last message and everything after it: \"{}\". Files changed by the model are not restored. \
         Send the new version with willy_send.",
        wtools::clip(&removed.content, 300)
    ))
}

pub async fn changes(state: &AppState, id: &str, args: &Value) -> Result<String> {
    let (root, base) = state.compared(id)?;
    let with_diff = args["diff"].as_bool().unwrap_or(true);
    let max_lines = args["max_lines"].as_u64().unwrap_or(300).clamp(20, 5000) as usize;
    tokio::task::spawn_blocking(move || -> Result<String> {
        if !worktree::is_repo(&root) {
            bail!("the session folder is not a git repository: no change tracking");
        }
        let c = worktree::changes(&root, &base)?;
        let mut out = format!("branch {} from {}, {} commit(s)\n", c.branch, c.base, c.commits);
        if c.files.is_empty() {
            out.push_str("No change.\n");
            return Ok(out);
        }
        for f in &c.files {
            let _ = writeln!(out, "{} {} (+{} -{})", f.status, f.path, f.added, f.removed);
        }
        if with_diff {
            let diff = worktree::diff(&root, &base)?;
            let total = diff.lines().count();
            out.push('\n');
            out.push_str(&diff.lines().take(max_lines).collect::<Vec<_>>().join("\n"));
            if total > max_lines {
                let _ = write!(out, "\n… ({} more lines, raise max_lines to see them)", total - max_lines);
            }
        }
        Ok(out)
    })
    .await?
}

pub fn read(state: &AppState, id: &str, args: &Value) -> Result<String> {
    let from = args["from"].as_u64().unwrap_or(0) as usize;
    let limit = args["limit"].as_u64().unwrap_or(40).clamp(1, 200) as usize;
    let settings = state.store.settings()?;
    let messages: Vec<_> = state.store.all_messages(id)?.into_iter().filter(|m| m.parent.is_none()).collect();
    let mut out = format!("{} messages, status: {}\n", messages.len(), status(state, id));
    for (i, m) in messages.iter().enumerate().skip(from).take(limit) {
        let m = &m.message;
        let line = match m.role.as_str() {
            _ if m.is_summary.is_some() => format!("summary of earlier messages: {}", wtools::clip(&m.content, 800)),
            "user" => match &m.origin {
                Some(origin) => format!("supervisor ({origin}): {}", m.content),
                None => format!("user: {}", m.content),
            },
            "assistant" => {
                let model = journal::speaker(m.bot.as_deref(), |bot| settings.bot_name(bot).to_string());
                let mut l = format!("{model}: {}", wtools::clip(m.content.trim(), 800));
                for tc in &m.tool_calls {
                    let _ = write!(l, "\n    → {} {}", tc.name, wtools::clip(&tc.arguments, 200));
                }
                l
            }
            "tool" => {
                let status = if m.is_error == Some(true) { "ERROR" } else { "ok" };
                format!("result {} ({status}): {}", m.name.as_deref().unwrap_or(""), wtools::clip(m.content.trim(), 300))
            }
            other => format!("{other}: {}", wtools::clip(&m.content, 300)),
        };
        let _ = writeln!(out, "[{i}] {line}");
    }
    if from + limit < messages.len() {
        let _ = writeln!(out, "… more from {}", from + limit);
    }
    Ok(out)
}
