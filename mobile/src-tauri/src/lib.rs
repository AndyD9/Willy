//! Willy sur iPhone : l'app relie le téléphone au Mac et montre ce que Willy y fait. Rien ne tourne
//! ici, ni modèle ni outil.
//!
//! - `line.rs` : la liaison, tenue ouverte et refaite quand elle tombe ;
//! - `shelf.rs` : ce que le téléphone garde (clé, Mac, dernière version connue) ;
//! - `face.rs` : Face ID avant un accord ;
//! - ici : ce que l'écran peut appeler.

mod face;
mod line;
mod shelf;
#[cfg(test)]
mod tests;

use line::{Failure, Line, Status};
use serde_json::Value;
use shelf::Shelf;
use std::sync::Arc;
use tauri::{AppHandle, Emitter as _, Manager as _, State, ipc::Response};
use willy_remote::Reach;
use willy_remote::protocol::Command;

type L<'a> = State<'a, Arc<Line>>;
type S<'a> = State<'a, Arc<Shelf>>;

fn text(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[tauri::command]
fn begin(line: L) -> Status {
    line.begin()
}

#[tauri::command]
fn wake(line: L) {
    line.wake();
}

#[tauri::command]
fn show(line: L, session: Option<String>) {
    line.show(session);
}

#[tauri::command]
fn direct(line: L) -> Option<bool> {
    line.direct()
}

#[tauri::command]
async fn pair(line: L<'_>, link: String) -> Result<String, Failure> {
    line.pair(&link).await
}

#[tauri::command]
fn cancel_pair(line: L) {
    line.cancel_pair();
}

#[tauri::command]
async fn forget(line: L<'_>) -> Result<(), String> {
    line.forget().await.map_err(text)
}

/// Une demande au Mac. Un accord n'y passe pas : il a sa commande, qui vérifie qui tient le téléphone.
#[tauri::command]
async fn run_on_mac(line: L<'_>, command: Command) -> Result<Value, Failure> {
    if gives(&command) {
        return Err(Failure { lost: false, message: "Un accord passe par « approve ».".into() });
    }
    line.run(command).await
}

fn gives(command: &Command) -> bool {
    matches!(command, Command::RespondPermission { allow: true, .. })
}

/// Donne l'accord demandé, après Face ID sauf pour une modification que le Mac dit ordinaire. `reason` :
/// ce que dit sa question. La page ne peut pas s'en passer d'elle-même.
#[tauri::command]
async fn approve(app: AppHandle, line: L<'_>, request_id: String, reason: String) -> Result<Value, Failure> {
    if !line.is_ordinary(&request_id) {
        face::confirm(&app, reason).await.map_err(|message| Failure { lost: false, message })?;
    }
    line.run(Command::RespondPermission { request_id, allow: true }).await
}

#[tauri::command]
async fn image(line: L<'_>, session: String, name: String) -> Result<Response, Failure> {
    line.image(&session, &name).await.map(Response::new)
}

#[tauri::command]
fn keep(line: L, shelf: S, name: String, text: String) -> Result<(), String> {
    // Mac oublié : rien de lui ne doit revenir après coup.
    if line.status().mac.is_none() {
        return Ok(());
    }
    shelf.keep(&name, &text).map_err(self::text)
}

#[tauri::command]
fn kept(shelf: S, name: String) -> Result<Option<String>, String> {
    shelf.kept(&name).map_err(text)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default().plugin(tauri_plugin_opener::init());
    #[cfg(target_os = "ios")]
    let app = app.plugin(tauri_plugin_biometric::init()).plugin(tauri_plugin_barcode_scanner::init());
    app.setup(|app| {
        let shelf = Arc::new(Shelf::new(app.path().app_data_dir()?)?);
        let screen = app.handle().clone();
        let line = Line::new(shelf.clone(), Reach::Internet, move |told| {
            let _ = screen.emit("told", told);
        });
        app.manage(shelf);
        app.manage(line.clone());
        tauri::async_runtime::spawn(line.hold());
        Ok(())
    })
    .invoke_handler(tauri::generate_handler![
        begin, wake, show, direct, pair, cancel_pair, forget, run_on_mac, approve, image, keep, kept
    ])
    .run(tauri::generate_context!())
    .expect("l'app ne peut pas s'ouvrir");
}
