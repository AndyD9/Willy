//! Commandes Tauri appelées par l'interface (`invoke("…")`), une famille par fichier.
//! Le nom vu par l'interface est celui de la fonction ; elles sont enregistrées dans `lib.rs`.

use crate::state::AppState;
use std::sync::Arc;
use tauri::State;

pub(crate) mod agents;
pub(crate) mod bots;
pub(crate) mod canvas;
pub(crate) mod files;
pub(crate) mod index;
pub(crate) mod machine;
pub(crate) mod mcp;
pub(crate) mod objectives;
pub(crate) mod phones;
pub(crate) mod projects;
pub(crate) mod room;
pub(crate) mod servers;
pub(crate) mod sessions;
pub(crate) mod settings;
pub(crate) mod skills;
pub(crate) mod supervise;
pub(crate) mod system;
pub(crate) mod terminal;
pub(crate) mod turns;

type S<'a> = State<'a, Arc<AppState>>;

/// Un travail qui peut durer (git, disque, longue conversation) : hors du fil de la fenêtre, qui se
/// figerait, et hors du fil asynchrone.
async fn apart<T: Send + 'static>(
    state: &S<'_>,
    work: impl FnOnce(&Arc<AppState>) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || work(&state)).await.map_err(e)?
}

fn e<E: std::fmt::Display>(err: E) -> String {
    format!("{err:#}")
}
