//! Terminal intégré : un pseudo-terminal par onglet, ouvert dans le dossier de la session.

use super::{e, S};
use crate::terminal::{self, Spawn, Terminals};
use base64::Engine;
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

#[derive(Clone, Serialize)]
struct TermOutput {
    id: String,
    /// Octets bruts encodés en base64 (une séquence UTF-8 peut être coupée entre deux lectures).
    data: String,
}

/// Transmet à l'interface la sortie du terminal `id`.
pub(super) fn emit_output(app: &AppHandle, id: &str, bytes: &[u8]) {
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    let _ = app.emit("term", TermOutput { id: id.to_string(), data });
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
    let id = terminal::new_id();
    let (a, b, out_id, exit_id) = (app.clone(), app, id.clone(), id.clone());
    terms
        .open(
            &id,
            Spawn { cwd: &root, cols, rows, program: None },
            move |bytes| emit_output(&a, &out_id, bytes),
            move || {
                let _ = b.emit("term-exit", exit_id);
            },
        )
        .map_err(e)?;
    Ok(id)
}

#[tauri::command]
pub(crate) fn term_write(state: S, terms: State<'_, Terminals>, id: String, data: String) -> Result<(), String> {
    // Terminal d'un agent : la frappe compte pour son statut (son écho n'est pas du travail).
    state.agent_runs.input(&id);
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
