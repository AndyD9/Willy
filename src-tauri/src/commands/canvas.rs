//! Canevas de design de la session : affichés par le panneau à côté du fil, où l'utilisateur
//! déplace et redimensionne les cadres.

use super::{e, S};
use crate::canvas::{self, CanvasView, Placement};
use serde::Serialize;

#[derive(Serialize)]
pub(crate) struct CanvasOverview {
    /// Adresse sous laquelle les cadres de la session sont servis : `<base_url>/<canevas>/<cadre>.html`.
    base_url: String,
    canvases: Vec<CanvasView>,
}

#[tauri::command]
pub(crate) async fn canvas_list(state: S<'_>, session_id: String) -> Result<CanvasOverview, String> {
    let root = state.store.session_root(&session_id).map_err(e)?;
    let base = state.designs.base(state.inner()).await.map_err(e)?;
    Ok(CanvasOverview { base_url: format!("{base}/{session_id}"), canvases: canvas::list(&root) })
}

/// Enregistre un cadre retouché sur le canevas, s'il est encore à la version `base` ; renvoie la
/// nouvelle version de son fichier.
#[tauri::command]
pub(crate) fn canvas_save(state: S, session_id: String, canvas: String, id: String, html: String, base: u64) -> Result<u64, String> {
    let root = state.store.session_root(&session_id).map_err(e)?;
    canvas::save_retouched(&root, &canvas, &id, &html, base).map_err(e)
}

#[tauri::command]
pub(crate) fn canvas_place(state: S, session_id: String, canvas: String, id: String, place: Placement) -> Result<(), String> {
    let root = state.store.session_root(&session_id).map_err(e)?;
    canvas::place_frame(&root, &canvas, &id, &place).map_err(e)
}
