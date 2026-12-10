//! Skills d'un projet : liste, création, import, suppression.

use super::{e, S};
use crate::skills::{self, Skill};
use crate::state::AppState;
use serde::Serialize;
use std::path::PathBuf;

#[derive(Serialize)]
pub(crate) struct SkillsOverview {
    skills: Vec<Skill>,
    global_dir: String,
    /// Absent sans projet ouvert.
    project_dir: Option<String>,
}

/// Dossier du projet ; sans projet, un chemin vide : seuls les skills globaux sont alors lus.
fn root(state: &AppState, project_id: &Option<String>) -> Result<Option<PathBuf>, String> {
    project_id.as_ref().map(|id| state.store.project(id).map(|p| PathBuf::from(p.path)).map_err(e)).transpose()
}

fn overview(root: &Option<PathBuf>) -> SkillsOverview {
    SkillsOverview {
        skills: match root {
            Some(r) => skills::list(r),
            None => skills::list_global(),
        },
        global_dir: skills::global_dir().display().to_string(),
        project_dir: root.as_ref().map(|r| skills::project_dir(r).display().to_string()),
    }
}

/// Dossier où ranger un nouveau skill : celui du projet, ou le global.
fn target(root: &Option<PathBuf>, global: bool) -> Result<PathBuf, String> {
    match (global, root) {
        (true, _) => Ok(skills::global_dir()),
        (false, Some(r)) => Ok(skills::project_dir(r)),
        (false, None) => Err("ouvre un projet pour y ranger un skill".into()),
    }
}

#[tauri::command]
pub(crate) fn skills_list(state: S, project_id: Option<String>) -> Result<SkillsOverview, String> {
    Ok(overview(&root(&state, &project_id)?))
}

/// Crée un skill à compléter et renvoie le chemin de son `SKILL.md`.
#[tauri::command]
pub(crate) fn skill_create(
    state: S,
    project_id: Option<String>,
    global: bool,
    name: String,
    description: String,
) -> Result<String, String> {
    let root = root(&state, &project_id)?;
    let file = skills::create(&target(&root, global)?, &name, &description).map_err(e)?;
    Ok(file.display().to_string())
}

/// Copie un skill existant (dossier qui contient `SKILL.md`, ou ce fichier) ; renvoie le dossier créé.
#[tauri::command]
pub(crate) fn skill_import(state: S, project_id: Option<String>, global: bool, path: String) -> Result<String, String> {
    let root = root(&state, &project_id)?;
    skills::import(&target(&root, global)?, &PathBuf::from(path)).map(|dir| dir.display().to_string()).map_err(e)
}

#[tauri::command]
pub(crate) fn skill_remove(state: S, project_id: Option<String>, dir: String) -> Result<(), String> {
    let root = root(&state, &project_id)?;
    skills::remove(root.as_deref(), &PathBuf::from(dir)).map_err(e)
}
