mod agent;
mod agents;
mod app_id;
mod assess;
mod awake;
mod batch;
mod bots;
mod browser;
mod canvas;
mod checkpoint;
mod clock;
mod commands;
mod compact;
mod editor;
mod feed;
mod headless;
mod images;
mod index;
mod json_file;
mod llm;
mod loopguard;
mod machine;
mod mcp;
mod mcp_http;
mod mentions;
#[cfg(test)]
mod mock_llm;
mod objectives;
mod orchestrator;
mod remote;
mod room;
mod rounds;
mod runner;
mod secrets;
mod servers;
mod skills;
mod state;
mod store;
mod supervise;
mod terminal;
#[cfg(test)]
mod testing;
mod text;
mod tools;
mod types;
mod worktree;

use feed::Happening;
use state::AppState;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{Emitter, Manager};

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
        let copied = rusqlite::Connection::open(&main).and_then(|c| c.execute("VACUUM INTO ?1", [dev.to_string_lossy().as_ref()]));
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

/// `willy mcp` : le serveur de pilotage en stdio (voir supervise/bridge.rs).
pub fn run_mcp() -> i32 {
    supervise::bridge::main()
}

/// Remet la fenêtre principale devant, cachée ou réduite.
#[cfg_attr(all(not(target_os = "macos"), debug_assertions), allow(dead_code))]
fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// `willy pdf-text <fichier>` : lit un PDF pour l'app qui l'a lancé (voir index/extract.rs).
pub const PDF_COMMAND: &str = index::PDF_COMMAND;
pub fn run_pdf(path: &str) -> i32 {
    index::print_pdf(std::path::Path::new(path))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // Une seule copie de l'app installée : relancée, elle réaffiche la fenêtre de la première au
    // lieu d'en ouvrir une seconde sur la même base. C'est aussi le seul moyen, hors macOS (pas de
    // Dock), de retrouver une fenêtre cachée par un objectif qui attend. Pas en développement :
    // `pnpm tauri dev` a le même identifiant et doit tourner à côté de l'app installée.
    #[cfg(all(desktop, not(debug_assertions)))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)));
    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            // Mises à jour depuis les releases GitHub (voir plugins.updater dans tauri.conf.json).
            #[cfg(desktop)]
            app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
            #[cfg(desktop)]
            app.handle().plugin(tauri_plugin_autostart::Builder::new().build())?;
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let store = store::Store::open(&database_path(&dir))?;
            let state = Arc::new(AppState::new(store, dir));
            // La fenêtre est un client comme un autre, abonné tant que l'app tourne.
            let window = app.handle().clone();
            let watching = state.feed.subscribe(Box::new(move |event| {
                let _ = match &event.what {
                    Happening::Agent(_) => window.emit("agent", event),
                    Happening::Signal { name, payload } => window.emit(name, payload),
                };
            }));
            app.manage(watching);
            if state.store.settings()?.keep_awake
                && let Err(e) = state.awake.set(true)
            {
                eprintln!("impossible de garder le Mac éveillé : {e}");
            }
            let started = state.clone();
            tauri::async_runtime::spawn(async move {
                servers::close_orphans(&started.data_dir);
                browser::close_orphans(&started.data_dir).await;
                supervise::apply(&started).await;
                remote::apply(&started).await
            });
            // Les réveils des objectifs de l'Assistant, tant que l'app tourne.
            tauri::async_runtime::spawn(objectives::run(state.clone()));
            // Fermer la fenêtre de l'écran de la machine rend la main à l'agent.
            #[cfg(target_os = "macos")]
            {
                let s = state.clone();
                machine::screen::init(app.handle().clone(), move || {
                    s.machine.give_back("");
                    s.signal("machine", "");
                });
            }
            app.manage(state);
            app.manage(terminal::Terminals::default());
            commands::agents::watch_status(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::settings::get_settings,
            commands::settings::save_settings,
            commands::settings::list_models,
            commands::settings::server_info,
            commands::settings::try_tools,
            commands::system::system_status,
            commands::system::set_open_at_login,
            commands::projects::list_projects,
            commands::projects::assistant_project,
            commands::projects::add_project,
            commands::projects::keep_loose_project,
            commands::projects::remove_project,
            commands::sessions::list_sessions,
            commands::sessions::create_session,
            commands::sessions::create_loose_session,
            commands::sessions::delete_session,
            commands::sessions::read_image,
            commands::sessions::rename_session,
            commands::sessions::set_session_mode,
            commands::sessions::session_changes,
            commands::sessions::session_diff,
            commands::sessions::launch_batch,
            commands::sessions::keep_session,
            commands::sessions::get_session_data,
            commands::sessions::running_sessions,
            commands::sessions::search_files,
            commands::sessions::open_instructions,
            commands::sessions::instructions_state,
            commands::files::open_file,
            commands::files::save_file,
            commands::files::find_files,
            commands::turns::send_message,
            commands::turns::cancel_queued,
            commands::turns::rewind_session,
            commands::turns::restorable_files,
            commands::turns::restore_preview,
            commands::turns::fork_session,
            commands::turns::summary_text,
            commands::turns::edit_summary,
            commands::sessions::search_messages,
            commands::turns::continue_session,
            commands::turns::add_pin,
            commands::turns::remove_pin,
            commands::turns::compact_session,
            commands::turns::plan_task,
            commands::turns::skip_step,
            commands::turns::cancel_turn,
            commands::turns::respond_permission,
            commands::supervise::supervise_info,
            commands::supervise::supervise_new_token,
            commands::supervise::set_supervision,
            commands::mcp::mcp_status,
            commands::mcp::mcp_trust,
            commands::mcp::mcp_restart,
            commands::mcp::mcp_config_file,
            commands::mcp::mcp_add,
            commands::mcp::mcp_remove,
            commands::mcp::mcp_login,
            commands::mcp::mcp_login_cancel,
            commands::mcp::mcp_logout,
            commands::mcp::mcp_set_secret,
            commands::mcp::mcp_protect,
            commands::skills::skills_list,
            commands::skills::skill_create,
            commands::skills::skill_import,
            commands::skills::skill_remove,
            commands::index::index_status,
            commands::index::index_running,
            commands::index::add_doc_source,
            commands::index::remove_doc_source,
            commands::index::index_project,
            commands::index::search_docs,
            commands::agents::list_agents,
            commands::agents::agent_close,
            commands::agents::set_session_agent,
            commands::bots::set_session_lead,
            commands::bots::invite_bot,
            commands::bots::set_session_model,
            commands::bots::agent_models,
            commands::bots::dismiss_bot,
            commands::room::open_room,
            commands::room::launch_proposal,
            commands::room::ignore_proposal,
            commands::room::set_overseer,
            commands::agents::agent_attach,
            commands::agents::agent_open,
            commands::canvas::canvas_list,
            commands::canvas::canvas_place,
            commands::canvas::canvas_save,
            commands::servers::list_servers,
            commands::servers::stop_server,
            commands::terminal::term_open,
            commands::terminal::term_write,
            commands::terminal::term_resize,
            commands::terminal::term_close,
            commands::machine::machine_status,
            commands::machine::machine_prepare,
            commands::machine::machine_cancel_prepare,
            commands::machine::machine_start,
            commands::machine::machine_stop,
            commands::machine::machine_pause,
            commands::machine::machine_resume,
            commands::machine::machine_delete,
            commands::machine::machine_set_resources,
            commands::machine::machine_open_exchange,
            commands::machine::machine_show_screen,
            commands::machine::machine_take_control,
            commands::machine::machine_give_back,
            commands::machine::machine_stats,
            commands::machine::machine_snapshot,
            commands::machine::machine_restore,
            commands::machine::machine_delete_snapshot,
            commands::machine::machine_set_internet,
            commands::machine::machine_network,
            commands::machine::machine_share_folder,
            commands::machine::machine_unshare_folder,
            commands::objectives::objectives_list,
            commands::objectives::objective_create,
            commands::objectives::objective_set_state,
            commands::objectives::objective_set_budget,
            commands::objectives::objective_wake_now,
            commands::objectives::objective_seen,
            commands::objectives::objectives_stop_all,
            commands::objectives::memory_open,
            commands::phones::phones_info,
            commands::phones::phone_invite,
            commands::phones::phone_invite_cancel,
            commands::phones::phone_answer,
            commands::phones::phone_remove,
        ])
        .build(tauri::generate_context!())
        .expect("erreur au lancement de Willy")
        .run(|app, event| match event {
            // Un objectif attend un réveil : fermer la fenêtre la cache, l'app continue (le Dock,
            // ou relancer l'app, la rouvre). Quitter (⌘Q) arrête tout ; les réveils manqués passent
            // au lancement suivant.
            tauri::RunEvent::WindowEvent { label, event: tauri::WindowEvent::CloseRequested { api, .. }, .. } if label == "main" => {
                let state = app.state::<Arc<AppState>>();
                if state.objectives.has_wakes(&state.data_dir)
                    && let Some(w) = app.get_webview_window("main")
                {
                    api.prevent_close();
                    let _ = w.hide();
                }
            }
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => show_main(app),
            // Les navigateurs sans fenêtre et les serveurs lancés par l'agent ne doivent pas
            // survivre à l'app ; la machine s'éteint proprement avec elle.
            tauri::RunEvent::Exit => {
                let state = app.state::<Arc<AppState>>();
                state.browsers.close_all();
                state.servers.close_all();
                state.machine.shutdown();
                remote::close(&state);
                let _ = state.awake.set(false);
            }
            _ => {}
        });
}
