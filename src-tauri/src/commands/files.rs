//! Éditeur de fichier : ouvrir, enregistrer et chercher un fichier du dossier de la session.

use super::{e, S};
use crate::{editor, tools};

#[tauri::command]
pub(crate) async fn open_file(state: S<'_>, session_id: String, path: String) -> Result<editor::Opened, String> {
    let root = state.store.session_root(&session_id).map_err(e)?;
    tauri::async_runtime::spawn_blocking(move || editor::open(&root, &path)).await.map_err(e)?.map_err(e)
}

/// Renvoie la nouvelle empreinte du fichier, ou null s'il a changé sur le disque depuis sa
/// lecture (`version`) : rien n'est alors écrit, sauf avec `force`.
#[tauri::command]
pub(crate) async fn save_file(
    state: S<'_>,
    session_id: String,
    path: String,
    text: String,
    version: String,
    force: bool,
) -> Result<Option<String>, String> {
    let root = state.store.session_root(&session_id).map_err(e)?;
    tauri::async_runtime::spawn_blocking(move || editor::save(&root, &path, &text, &version, force))
        .await
        .map_err(e)?
        .map_err(e)
}

/// Fichiers du dossier de la session qui correspondent à la saisie, ceux que git ignore compris.
#[tauri::command]
pub(crate) async fn find_files(state: S<'_>, session_id: String, query: String) -> Result<Vec<String>, String> {
    let root = state.store.session_root(&session_id).map_err(e)?;
    tauri::async_runtime::spawn_blocking(move || tools::search_editable(&root, &query)).await.map_err(e)
}
