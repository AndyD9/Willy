//! Terminal intégré : un pseudo-terminal par onglet, ouvert dans le dossier de la session.

use super::{e, S};
use crate::terminal::Terminals;
use base64::Engine;
use serde::Serialize;
use std::sync::{Arc, OnceLock};
use tauri::{AppHandle, Emitter, State};

#[derive(Clone, Serialize)]
struct TermOutput {
    id: String,
    /// Octets bruts encodés en base64 (une séquence UTF-8 peut être coupée entre deux lectures).
    data: String,
}

#[tauri::command]
pub(crate) fn term_open(
    app: AppHandle,
    state: S,
    terms: State<'_, Terminals>,
    session_id: String,
    cols: u16,
    rows: u16,
) -> Result<String, String> {
    let root = state.store.session_root(&session_id).map_err(e)?;
    let id_cell = Arc::new(OnceLock::<String>::new());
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
pub(crate) fn term_write(terms: State<'_, Terminals>, id: String, data: String) -> Result<(), String> {
    terms.write(&id, data.as_bytes()).map_err(e)
}

#[tauri::command]
pub(crate) fn term_resize(terms: State<'_, Terminals>, id: String, cols: u16, rows: u16) -> Result<(), String> {
    terms.resize(&id, cols, rows).map_err(e)
}

#[tauri::command]
pub(crate) fn term_close(terms: State<'_, Terminals>, id: String) {
    terms.close(&id);
}
