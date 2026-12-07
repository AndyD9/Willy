mod agent;
mod compact;
mod headless;
mod index;
mod llm;
mod loopguard;
mod mcp;
mod orchestrator;
#[cfg(test)]
mod mock_llm;
mod state;
mod store;
mod terminal;
mod tools;
mod types;
mod worktree;

use serde::Serialize;
use state::AppState;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};
use base64::Engine;
use tokio_util::sync::CancellationToken;
use types::*;

type S<'a> = State<'a, Arc<AppState>>;

fn e<E: std::fmt::Display>(err: E) -> String {
    format!("{err:#}")
}

#[tauri::command]
fn get_settings(state: S) -> Result<Settings, String> {
    state.store.settings().map_err(e)
}

#[tauri::command]
fn save_settings(state: S, settings: Settings) -> Result<(), String> {
    state.store.save_settings(&settings).map_err(e)
}

#[tauri::command]
async fn list_models(state: S<'_>, server: Server) -> Result<Vec<String>, String> {
    llm::list_models(&state.http, &server).await.map_err(e)
}

#[tauri::command]
async fn server_info(state: S<'_>, server: Server) -> Result<llm::ServerInfo, String> {
    llm::server_info(&state.http, &server).await.map_err(e)
}

#[tauri::command]
fn list_projects(state: S) -> Result<Vec<Project>, String> {
    state.store.projects().map_err(e)
}

#[tauri::command]
fn add_project(state: S, path: String) -> Result<Project, String> {
    if !PathBuf::from(&path).is_dir() {
        return Err(format!("{path} n'est pas un dossier"));
    }
    state.store.add_project(&path).map_err(e)
}

#[tauri::command]
fn remove_project(state: S, id: String) -> Result<(), String> {
    state.store.remove_project(&id).map_err(e)
}

#[tauri::command]
fn list_sessions(state: S, project_id: String) -> Result<Vec<Session>, String> {
    state.store.sessions(&project_id).map_err(e)
}

/// `isolated` : la session travaille dans son propre worktree git, sur sa propre branche.
#[tauri::command]
async fn create_session(state: S<'_>, project_id: String, isolated: bool) -> Result<Session, String> {
    let session = state.store.create_session(&project_id).map_err(e)?;
    if isolated {
        let project = state.store.project(&project_id).map_err(e)?;
        let (data_dir, sid) = (state.data_dir.clone(), session.id.clone());
        let created = tauri::async_runtime::spawn_blocking(move || {
            worktree::create(&PathBuf::from(&project.path), &data_dir, &project.name, &sid)
        })
        .await
        .map_err(e)?;
        match created {
            Ok(wt) => state
                .store
                .set_worktree(&session.id, &wt.path.to_string_lossy(), &wt.branch, &wt.base)
                .map_err(e)?,
            Err(err) => {
                let _ = state.store.delete_session(&session.id);
                return Err(format!("{err:#}"));
            }
        }
    }
    state.store.session(&session.id).map_err(e)
}

#[tauri::command]
async fn delete_session(state: S<'_>, id: String) -> Result<(), String> {
    if let Some(t) = state.running.lock().unwrap().get(&id) {
        t.cancel();
    }
    let session = state.store.session(&id).map_err(e)?;
    if let Some(wt) = session.worktree {
        let project = state.store.project(&session.project_id).map_err(e)?;
        tauri::async_runtime::spawn_blocking(move || worktree::remove(&PathBuf::from(project.path), &PathBuf::from(wt)))
            .await
            .map_err(e)?
            .map_err(e)?;
    }
    state.store.delete_session(&id).map_err(e)
}

/// Modifications de la session : par rapport à son point de départ si elle est isolée,
/// sinon par rapport au dernier commit. None si le dossier n'est pas un dépôt git.
#[tauri::command]
async fn session_changes(state: S<'_>, id: String) -> Result<Option<worktree::Changes>, String> {
    let session = state.store.session(&id).map_err(e)?;
    let root = state.store.session_root(&id).map_err(e)?;
    let base = session.base.unwrap_or_else(|| "HEAD".into());
    tauri::async_runtime::spawn_blocking(move || {
        if !worktree::is_repo(&root) {
            return Ok(None);
        }
        worktree::changes(&root, &base).map(Some)
    })
    .await
    .map_err(e)?
    .map_err(e)
}

#[tauri::command]
async fn session_diff(state: S<'_>, id: String) -> Result<String, String> {
    let session = state.store.session(&id).map_err(e)?;
    let root = state.store.session_root(&id).map_err(e)?;
    let base = session.base.unwrap_or_else(|| "HEAD".into());
    tauri::async_runtime::spawn_blocking(move || worktree::diff(&root, &base)).await.map_err(e)?.map_err(e)
}

/// Change le mode d'autorisation d'une session ; il devient aussi celui des prochaines sessions.
#[tauri::command]
fn set_session_mode(state: S, id: String, mode: String) -> Result<(), String> {
    if !["manual", "auto", "full", "yolo"].contains(&mode.as_str()) {
        return Err(format!("mode inconnu : {mode}"));
    }
    state.store.set_session_mode(&id, &mode).map_err(e)
}

#[tauri::command]
fn rename_session(state: S, id: String, title: String) -> Result<(), String> {
    state.store.rename_session(&id, &title).map_err(e)
}

#[derive(Serialize)]
struct SessionData {
    messages: Vec<StoredMessage>,
    plan: Vec<TodoItem>,
    running: bool,
    /// Fichier d'instructions du projet (WILLY.md, AGENTS.md ou CLAUDE.md).
    instructions: Option<String>,
    usage: Option<ContextUsage>,
}

#[tauri::command]
fn get_session_data(state: S, id: String) -> Result<SessionData, String> {
    let root = state.store.session_root(&id).map_err(e)?;
    let settings = state.store.settings().map_err(e)?;
    Ok(SessionData {
        messages: state.store.all_messages(&id).map_err(e)?,
        plan: state.store.plan(&id).map_err(e)?,
        running: state.running.lock().unwrap().contains_key(&id),
        instructions: agent::instructions_file(&root).map(String::from),
        usage: agent::estimate_usage(&state, &id, &root, &settings).ok(),
    })
}

/// Prépare le contexte d'un tour d'agent et marque la session comme occupée.
fn start_run(app: AppHandle, state: &S, session_id: String) -> Result<agent::Ctx, String> {
    let root = state.store.session_root(&session_id).map_err(e)?;
    let settings = state.store.settings().map_err(e)?;
    if settings.endpoint("main").model.trim().is_empty() {
        return Err("Aucun modèle choisi : ouvre les réglages.".into());
    }
    let cancel = CancellationToken::new();
    {
        let mut running = state.running.lock().unwrap();
        if running.contains_key(&session_id) {
            return Err("Willy travaille déjà dans cette session.".into());
        }
        running.insert(session_id.clone(), cancel.clone());
    }
    Ok(agent::Ctx {
        emitter: Arc::new(move |env: EventEnvelope| {
            let _ = app.emit("agent", env);
        }),
        state: state.inner().clone(),
        session_id,
        root,
        settings,
        cancel,
    })
}

#[tauri::command]
fn send_message(
    app: AppHandle,
    state: S,
    session_id: String,
    text: String,
    attachments: Vec<String>,
) -> Result<(), String> {
    let ctx = start_run(app, &state, session_id)?;
    tauri::async_runtime::spawn(agent::run_turn(ctx, text, attachments));
    Ok(())
}

#[derive(Serialize)]
struct Rewound {
    text: String,
    attachments: Vec<String>,
}

/// Retire le dernier message de l'utilisateur et la suite, pour le renvoyer ou le modifier.
/// Les fichiers déjà modifiés par l'agent ne sont pas restaurés.
#[tauri::command]
fn rewind_session(state: S, session_id: String, expected: String) -> Result<Option<Rewound>, String> {
    if state.running.lock().unwrap().contains_key(&session_id) {
        return Err("Willy travaille encore dans cette session.".into());
    }
    let m = state.store.rewind_last_user(&session_id, &expected).map_err(e)?;
    Ok(m.map(|m| Rewound { text: m.content, attachments: m.attachments }))
}

#[tauri::command]
fn compact_session(app: AppHandle, state: S, session_id: String) -> Result<(), String> {
    let ctx = start_run(app, &state, session_id)?;
    tauri::async_runtime::spawn(agent::run_compact(ctx));
    Ok(())
}

#[derive(serde::Serialize)]
struct McpOverview {
    servers: Vec<mcp::ServerStatus>,
    errors: Vec<String>,
    global_config: String,
    project_config: String,
}

async fn mcp_overview(state: &AppState, root: &std::path::Path) -> McpOverview {
    let (servers, errors) = state.mcp.status(root).await;
    McpOverview {
        servers,
        errors,
        global_config: mcp::global_config_path().display().to_string(),
        project_config: root.join(".mcp.json").display().to_string(),
    }
}

/// État des serveurs MCP d'un projet ; `start` les lance s'ils ne tournent pas.
#[tauri::command]
async fn mcp_status(state: S<'_>, project_id: String, start: bool) -> Result<McpOverview, String> {
    let root = std::path::PathBuf::from(state.store.project(&project_id).map_err(e)?.path);
    if start {
        state.mcp.tools_for(&root).await;
    }
    Ok(mcp_overview(&state, &root).await)
}

#[tauri::command]
async fn mcp_restart(state: S<'_>, project_id: String) -> Result<McpOverview, String> {
    let root = std::path::PathBuf::from(state.store.project(&project_id).map_err(e)?.path);
    state.mcp.restart(&root).await;
    state.mcp.tools_for(&root).await;
    Ok(mcp_overview(&state, &root).await)
}

/// Crée le fichier de configuration s'il n'existe pas et renvoie son chemin.
#[tauri::command]
fn mcp_config_file(state: S, project_id: Option<String>) -> Result<String, String> {
    let path = match project_id {
        Some(id) => std::path::PathBuf::from(state.store.project(&id).map_err(e)?.path).join(".mcp.json"),
        None => mcp::global_config_path(),
    };
    if !path.exists() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(e)?;
        }
        std::fs::write(&path, "{\n  \"mcpServers\": {}\n}\n").map_err(e)?;
    }
    Ok(path.display().to_string())
}

#[tauri::command]
fn plan_task(app: AppHandle, state: S, session_id: String, text: String) -> Result<(), String> {
    let ctx = start_run(app, &state, session_id)?;
    tauri::async_runtime::spawn(agent::run_plan(ctx, text));
    Ok(())
}

/// Passer une étape du plan en cours (prise en compte avant son lancement).
#[tauri::command]
fn skip_step(state: S, session_id: String, index: usize) {
    state.skipped.lock().unwrap().entry(session_id).or_default().insert(index);
}

#[tauri::command]
fn cancel_turn(state: S, session_id: String) {
    if let Some(t) = state.running.lock().unwrap().get(&session_id) {
        t.cancel();
    }
}

#[tauri::command]
fn respond_permission(state: S, request_id: String, decision: String) {
    if let Some(tx) = state.pending.lock().unwrap().remove(&request_id) {
        let _ = tx.send(decision);
    }
}

#[tauri::command]
async fn search_files(state: S<'_>, session_id: String, query: String) -> Result<Vec<String>, String> {
    let root = state.store.session_root(&session_id).map_err(e)?;
    tauri::async_runtime::spawn_blocking(move || tools::search_paths(&root, &query))
        .await
        .map_err(e)
}

// ---------- index des documents ----------

#[tauri::command]
fn index_status(state: S, project_id: String) -> Result<index::Status, String> {
    index::status(&state.store, &project_id).map_err(e)
}

#[tauri::command]
fn index_running(state: S, project_id: String) -> bool {
    state.indexing.lock().unwrap().contains(&project_id)
}

#[tauri::command]
fn add_doc_source(state: S, project_id: String, path: String) -> Result<(), String> {
    index::add_source(&state.store, &project_id, &path).map_err(e)
}

#[tauri::command]
fn remove_doc_source(state: S, project_id: String, path: String) -> Result<(), String> {
    index::remove_source(&state.store, &project_id, &path).map_err(e)
}

/// Lance l'indexation en arrière-plan ; la progression arrive par l'événement "index".
#[tauri::command]
fn index_project(app: AppHandle, state: S, project_id: String) -> Result<(), String> {
    let project = state.store.project(&project_id).map_err(e)?;
    if !state.indexing.lock().unwrap().insert(project_id.clone()) {
        return Err("Indexation déjà en cours.".into());
    }
    let st = state.inner().clone();
    tauri::async_runtime::spawn(async move {
        let settings = st.store.settings().unwrap_or_default();
        let a = app.clone();
        let progress = move |p: index::Progress| {
            let _ = a.emit("index", p);
        };
        let r = index::sync(&st.store, &st.http, &settings, &project_id, &PathBuf::from(&project.path), &progress).await;
        st.indexing.lock().unwrap().remove(&project_id);
        if let Err(err) = r {
            let _ = app.emit(
                "index",
                index::Progress { project_id, phase: format!("error:{err:#}"), done: 0, total: 0, current: None },
            );
        }
    });
    Ok(())
}

#[tauri::command]
async fn search_docs(state: S<'_>, project_id: String, query: String) -> Result<Vec<index::Hit>, String> {
    let settings = state.store.settings().map_err(e)?;
    index::search(&state.store, &state.http, &settings, &project_id, &query, 10).await.map_err(e)
}

// ---------- terminal ----------

#[derive(Clone, Serialize)]
struct TermOutput {
    id: String,
    /// Octets bruts encodés en base64 (une séquence UTF-8 peut être coupée entre deux lectures).
    data: String,
}

#[tauri::command]
fn term_open(
    app: AppHandle,
    state: S,
    terms: State<'_, terminal::Terminals>,
    session_id: String,
    cols: u16,
    rows: u16,
) -> Result<String, String> {
    let root = state.store.session_root(&session_id).map_err(e)?;
    let id_cell = Arc::new(std::sync::OnceLock::<String>::new());
    let (a, b, c1, c2) = (app.clone(), app, id_cell.clone(), id_cell.clone());
    let id = terms
        .open(
            &root,
            cols,
            rows,
            move |bytes| {
                // La sortie peut arriver avant que l'id soit connu : on attend qu'il le soit.
                let id = loop {
                    if let Some(id) = c1.get() {
                        break id.clone();
                    }
                    std::thread::yield_now();
                };
                let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                let _ = a.emit("term", TermOutput { id, data });
            },
            move || {
                if let Some(id) = c2.get() {
                    let _ = b.emit("term-exit", id.clone());
                }
            },
        )
        .map_err(e)?;
    let _ = id_cell.set(id.clone());
    Ok(id)
}

#[tauri::command]
fn term_write(terms: State<'_, terminal::Terminals>, id: String, data: String) -> Result<(), String> {
    terms.write(&id, data.as_bytes()).map_err(e)
}

#[tauri::command]
fn term_resize(terms: State<'_, terminal::Terminals>, id: String, cols: u16, rows: u16) -> Result<(), String> {
    terms.resize(&id, cols, rows).map_err(e)
}

#[tauri::command]
fn term_close(terms: State<'_, terminal::Terminals>, id: String) {
    terms.close(&id);
}

/// Base de données : `willy.db` pour l'app installée, `willy-dev.db` pour `pnpm tauri dev`,
/// pour que les essais de développement ne touchent pas aux vraies sessions. Au premier
/// lancement en dev, la base de l'app est copiée (réglages, projets et sessions compris).
pub(crate) fn database_path(dir: &std::path::Path) -> PathBuf {
    let main = dir.join("willy.db");
    if !cfg!(debug_assertions) {
        return main;
    }
    let dev = dir.join("willy-dev.db");
    if !dev.exists() && main.exists() {
        // VACUUM INTO donne une copie cohérente même si la base est en mode WAL.
        let copied = rusqlite::Connection::open(&main).and_then(|c| {
            c.execute("VACUUM INTO ?1", [dev.to_string_lossy().as_ref()])
        });
        if let Err(e) = copied {
            eprintln!("copie de willy.db vers willy-dev.db impossible : {e}");
        }
    }
    dev
}

/// `willy run …` : Willy sans fenêtre (voir headless.rs). Renvoie le code de sortie.
pub fn run_cli(args: &[String]) -> i32 {
    headless::main(args)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            // Mises à jour depuis les releases GitHub (voir plugins.updater dans tauri.conf.json).
            #[cfg(desktop)]
            app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let store = store::Store::open(&database_path(&dir))?;
            app.manage(Arc::new(AppState::new(store, dir)));
            app.manage(terminal::Terminals::default());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            list_models,
            server_info,
            list_projects,
            add_project,
            remove_project,
            list_sessions,
            create_session,
            delete_session,
            rename_session,
            set_session_mode,
            session_changes,
            session_diff,
            get_session_data,
            send_message,
            rewind_session,
            compact_session,
            plan_task,
            skip_step,
            mcp_status,
            mcp_restart,
            mcp_config_file,
            cancel_turn,
            respond_permission,
            search_files,
            index_status,
            index_running,
            add_doc_source,
            remove_doc_source,
            index_project,
            search_docs,
            term_open,
            term_write,
            term_resize,
            term_close,
        ])
        .run(tauri::generate_context!())
        .expect("erreur au lancement de Willy");
}
