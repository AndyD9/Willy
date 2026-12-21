//! Sessions sans dossier : chacune a son projet caché (`Project::loose`), dont le dossier est créé
//! pour elle dans `~/Willy/Sessions`. Rangée dans Dossiers, elle garde ce dossier : les agents CLI,
//! qui retrouvent leur conversation par le dossier où ils travaillent, la reprennent.

use super::*;
use std::path::PathBuf;

/// Nom du projet d'une session sans dossier, tant qu'elle n'est pas rangée.
pub const LOOSE_NAME: &str = "Sans dossier";

/// Un dossier neuf dans `parent`, nommé `stamp`, ou `stamp (2)`… s'il existe déjà.
fn new_dir(parent: &Path, stamp: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(parent)?;
    for n in 1.. {
        let dir = parent.join(if n == 1 { stamp.to_string() } else { format!("{stamp} ({n})") });
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    unreachable!()
}

impl Store {
    /// Le projet caché d'une nouvelle session sans dossier, avec son dossier à lui dans `parent`,
    /// nommé d'après le moment de sa création (`stamp`).
    pub fn add_loose_project(&self, parent: &Path, stamp: &str) -> Result<Project> {
        let dir = new_dir(parent, stamp)?;
        let p = Project {
            id: uuid::Uuid::new_v4().to_string(),
            name: LOOSE_NAME.into(),
            path: dir.to_string_lossy().into(),
            created_at: now(),
            is_git: false,
            loose: true,
        };
        self.conn.lock().unwrap().execute(
            "INSERT INTO projects(id, name, path, created_at, loose) VALUES(?1, ?2, ?3, ?4, '1')",
            params![p.id, p.name, p.path, p.created_at],
        )?;
        Ok(p)
    }

    /// Le projet caché d'une session sans dossier qu'on vient de supprimer part avec elle, et son
    /// dossier aussi s'il est vide : ce qu'un bot y a écrit reste. Un vrai dossier n'est pas touché.
    pub fn drop_if_loose(&self, id: &str) -> Result<()> {
        let project = self.project(id)?;
        if project.loose {
            self.remove_project(id)?;
            let _ = std::fs::remove_dir(&project.path);
        }
        Ok(())
    }

    /// Range une session sans dossier dans Dossiers, sous son titre (ou le nom de son dossier tant
    /// qu'elle n'en a pas) : son dossier ne bouge pas.
    pub fn keep_loose_project(&self, id: &str) -> Result<Project> {
        let project = self.project(id)?;
        if !project.loose {
            bail!("ce n'est pas une session sans dossier");
        }
        let titled = self.sessions(id)?.into_iter().map(|s| s.title).find(|t| t != UNTITLED);
        let folder = Path::new(&project.path).file_name().map(|n| n.to_string_lossy().to_string());
        let name = titled.or(folder).unwrap_or(project.name);
        self.conn.lock().unwrap().execute("UPDATE projects SET loose=NULL, name=?2 WHERE id=?1", params![id, name])?;
        self.project(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loose_session_gets_its_own_folder_then_joins_the_folders() {
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let code = store.add_project(dir.to_str().unwrap()).unwrap();
        let parent = dir.join("Sessions");
        let first = store.add_loose_project(&parent, "2026-12-21 14h05").unwrap();
        let second = store.add_loose_project(&parent, "2026-12-21 14h05").unwrap();
        assert!(first.loose && !first.is_git);
        assert_eq!(first.name, LOOSE_NAME);
        assert!(Path::new(&first.path).is_dir());
        assert!(second.path.ends_with("2026-12-21 14h05 (2)"), "{}", second.path);
        // Les dossiers d'abord, puis les sessions sans dossier, la plus récente en tête.
        let ids: Vec<_> = store.projects().unwrap().into_iter().map(|p| (p.id, p.loose)).collect();
        assert_eq!(ids, [(code.id.clone(), false), (second.id.clone(), true), (first.id.clone(), true)]);

        // Rangée sous son titre, ou le nom de son dossier si elle n'en a pas encore.
        let session = store.create_session(&first.id).unwrap();
        store.rename_session(&session.id, "Recette").unwrap();
        let kept = store.keep_loose_project(&first.id).unwrap();
        assert!(!kept.loose);
        assert_eq!((kept.name.as_str(), kept.path.as_str()), ("Recette", first.path.as_str()));
        assert!(store.keep_loose_project(&first.id).is_err(), "déjà rangée");
        assert!(store.keep_loose_project(&code.id).is_err(), "un vrai dossier");
        let third = store.add_loose_project(&parent, "2026-12-22 08h00").unwrap();
        store.create_session(&third.id).unwrap();
        assert_eq!(store.keep_loose_project(&third.id).unwrap().name, "2026-12-22 08h00");

        // Supprimée, elle emporte son projet caché, et son dossier s'il est vide.
        let empty = store.add_loose_project(&parent, "vide").unwrap();
        let written = store.add_loose_project(&parent, "écrit").unwrap();
        std::fs::write(Path::new(&written.path).join("idee.md"), "# Une idée\n").unwrap();
        for p in [&empty, &written, &code] {
            store.drop_if_loose(&p.id).unwrap();
        }
        assert!(store.project(&empty.id).is_err() && !Path::new(&empty.path).exists());
        assert!(store.project(&written.id).is_err() && Path::new(&written.path).join("idee.md").exists());
        assert!(store.project(&code.id).is_ok(), "un vrai dossier reste");

        // Son dossier ajouté à la main la range aussi, sous le nom du dossier.
        let added = store.add_project(&second.path).unwrap();
        assert_eq!(added.id, second.id);
        assert!(!added.loose);
        assert_eq!(added.name, "2026-12-21 14h05 (2)");
    }
}
