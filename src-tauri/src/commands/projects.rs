//! Projets : liste, ajout, retrait.

use super::{e, S};
use crate::state::AppState;
use crate::terminal::Terminals;
use crate::types::*;
use crate::worktree;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::State;

#[tauri::command]
pub(crate) fn list_projects(state: S) -> Result<Vec<Project>, String> {
    state.store.projects().map_err(e)
}

/// Projet caché des conversations de l'Assistant, créé au premier appel.
#[tauri::command]
pub(crate) fn assistant_project(state: S) -> Result<Project, String> {
    state.assistant_project().map_err(e)
}

#[tauri::command]
pub(crate) fn add_project(state: S, path: String) -> Result<Project, String> {
    if !PathBuf::from(&path).is_dir() {
        return Err(format!("{path} n'est pas un dossier"));
    }
    state.store.add_project(&path).map_err(e)
}

/// Range une session sans dossier dans Dossiers : son dossier devient un dossier comme les autres.
#[tauri::command]
pub(crate) fn keep_loose_project(state: S, id: String) -> Result<Project, String> {
    state.store.keep_loose_project(&id).map_err(e)
}

/// La copie de travail d'une session isolée, restée sur le disque.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct KeptCopy {
    /// Titre de la session.
    title: String,
    path: String,
}

/// Retire le projet et ses sessions de Willy. Son dossier n'est pas touché. Les copies de ses sessions
/// isolées sont effacées quand elles n'ont rien à perdre ; les autres restent, et sont renvoyées.
#[tauri::command]
pub(crate) async fn remove_project(state: S<'_>, terms: State<'_, Terminals>, id: String) -> Result<Vec<KeptCopy>, String> {
    if id == crate::store::ASSISTANT_PROJECT {
        return Err("le projet de l'Assistant ne se retire pas".into());
    }
    let repo = PathBuf::from(state.store.project(&id).map_err(e)?.path);
    let room = state.store.room(&id).map_err(e)?;
    let sessions: Vec<Session> = state.store.sessions(&id).map_err(e)?.into_iter().chain(room).collect();
    for session in &sessions {
        super::sessions::halt(&state, &terms, &session.id)?;
    }
    let working = settle(&state, &sessions).await;
    state.store.remove_project(&id).map_err(e)?;
    // Un objectif disparaît avec sa conversation.
    state.objectives.with(&state.data_dir, |l| l.retain(|o| !sessions.iter().any(|s| s.id == o.session_id)));
    state.signal("objectives", "");
    for session in &sessions {
        state.forget(&session.id);
    }
    let (busy, idle): (Vec<_>, Vec<_>) = sessions.into_iter().partition(|s| working.contains(&s.id));
    let (mut kept, idle) = (copies(busy), copies(idle));
    // Le projet est déjà retiré : rien de ce qui suit n'est une erreur, au pire une copie est gardée.
    let all = idle.clone();
    kept.extend(tauri::async_runtime::spawn_blocking(move || clear(&repo, idle)).await.unwrap_or(all));
    Ok(kept)
}

/// Laisse aux tours interrompus le temps de finir ; renvoie les sessions qui travaillent encore après cinq secondes.
async fn settle(state: &AppState, sessions: &[Session]) -> Vec<String> {
    let mut left = 100;
    loop {
        let working: Vec<String> = sessions.iter().filter(|s| state.is_running(&s.id)).map(|s| s.id.clone()).collect();
        if working.is_empty() || left == 0 {
            return working;
        }
        left -= 1;
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn copies(sessions: Vec<Session>) -> Vec<KeptCopy> {
    sessions.into_iter().filter_map(|s| Some(KeptCopy { title: s.title, path: s.worktree? })).collect()
}

/// Efface les copies qui n'ont rien à perdre ; renvoie les autres, et celles que git n'a pas su lire ou effacer.
fn clear(repo: &Path, copies: Vec<KeptCopy>) -> Vec<KeptCopy> {
    copies.into_iter().filter(|c| !worktree::remove_if_spare(repo, Path::new(&c.path)).unwrap_or(false)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worktree::git;

    #[test]
    fn only_the_copies_with_work_in_them_are_kept() {
        let tmp = crate::testing::temp_dir();
        let repo = tmp.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["config", "user.email", "test@example.com"],
            &["config", "user.name", "Test"],
            &["commit", "-q", "--allow-empty", "-m", "init"],
        ] {
            git(&repo, args).unwrap();
        }
        let copy = |title: &str, id: &str| {
            let path = worktree::create(&repo, &tmp, "Repo", id).unwrap().path;
            KeptCopy { title: title.into(), path: path.to_string_lossy().into_owned() }
        };
        let (spare, used) = (copy("Vide", "00000000"), copy("En cours", "11111111"));
        let broken = KeptCopy { title: "Abîmée".into(), path: tmp.join("ailleurs").to_string_lossy().into_owned() };
        std::fs::create_dir_all(&broken.path).unwrap();
        std::fs::write(Path::new(&used.path).join("neuf.txt"), "neuf\n").unwrap();

        assert_eq!(clear(&repo, vec![spare.clone(), broken.clone(), used.clone()]), [broken, used.clone()]);
        assert!(!Path::new(&spare.path).exists() && Path::new(&used.path).join("neuf.txt").exists());
        std::fs::remove_dir_all(&tmp).ok();
    }
}
