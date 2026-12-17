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
pub(crate) mod sessions;
pub(crate) mod servers;
pub(crate) mod settings;
pub(crate) mod skills;
pub(crate) mod supervise;
pub(crate) mod system;
pub(crate) mod terminal;
pub(crate) mod turns;

type S<'a> = State<'a, Arc<AppState>>;

fn e<E: std::fmt::Display>(err: E) -> String {
    format!("{err:#}")
}
