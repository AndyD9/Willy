//! Les projets : les dossiers de l'utilisateur, celui, caché, de l'Assistant, et ce qui a été répondu
//! pour leurs connecteurs.

use super::*;
use crate::mcp::Trust;

/// La racine d'un dépôt (voir `Project::is_git`). Un fichier `.git` compte : c'est celui d'un worktree.
fn is_git(path: &str) -> bool {
    Path::new(path).join(".git").exists()
}

/// Colonnes lues par `project_row`, dans l'ordre.
const PROJECT_COLS: &str = "id, name, path, created_at, loose";

/// Une ligne `PROJECT_COLS` de la table des projets.
fn project_row(r: &rusqlite::Row) -> rusqlite::Result<Project> {
    let path: String = r.get(2)?;
    let loose = r.get::<_, Option<String>>(4)?.is_some();
    Ok(Project { id: r.get(0)?, name: r.get(1)?, is_git: is_git(&path), path, created_at: r.get(3)?, loose })
}

impl Store {
    /// Projets de l'utilisateur, sans celui de l'Assistant : ses dossiers, puis ses sessions sans
    /// dossier (`Project::loose`), de la plus récente à la plus ancienne.
    pub fn projects(&self) -> Result<Vec<Project>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(&format!(
            "SELECT {PROJECT_COLS} FROM projects WHERE id != ?1 ORDER BY loose IS NOT NULL, \
             CASE WHEN loose IS NULL THEN name END COLLATE NOCASE, created_at DESC, rowid DESC"
        ))?;
        let rows = st.query_map([ASSISTANT_PROJECT], project_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn project(&self, id: &str) -> Result<Project> {
        let c = self.conn.lock().unwrap();
        c.query_row(&format!("SELECT {PROJECT_COLS} FROM projects WHERE id=?1"), [id], project_row)
            .optional()?
            .ok_or_else(|| anyhow!("projet introuvable"))
    }

    pub fn add_project(&self, path: &str) -> Result<Project> {
        let name = Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string());
        {
            let c = self.conn.lock().unwrap();
            if let Some(id) = c
                .query_row("SELECT id FROM projects WHERE path=?1", [path], |r| r.get::<_, String>(0))
                .optional()?
            {
                // Le dossier d'une session sans dossier, ajouté à la main : elle y est rangée.
                c.execute("UPDATE projects SET loose=NULL, name=?2 WHERE id=?1 AND loose IS NOT NULL", params![id, name])?;
                drop(c);
                return self.project(&id);
            }
            let p = Project {
                id: uuid::Uuid::new_v4().to_string(),
                name,
                path: path.into(),
                created_at: now(),
                is_git: is_git(path),
                loose: false,
            };
            c.execute(
                "INSERT INTO projects(id, name, path, created_at) VALUES(?1, ?2, ?3, ?4)",
                params![p.id, p.name, p.path, p.created_at],
            )?;
            Ok(p)
        }
    }

    /// Projet caché qui porte les conversations de l'Assistant, créé au premier appel. `dir` est
    /// son dossier dans les données de l'app : il ne sert de racine qu'en attendant que ses outils
    /// visent la machine.
    pub fn assistant_project(&self, dir: &Path) -> Result<Project> {
        std::fs::create_dir_all(dir)?;
        let path = dir.to_string_lossy();
        self.conn.lock().unwrap().execute(
            "INSERT INTO projects(id, name, path, created_at) VALUES(?1, 'Assistant', ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET path=excluded.path",
            params![ASSISTANT_PROJECT, path, now()],
        )?;
        self.project(ASSISTANT_PROJECT)
    }

    /// La session est une conversation de l'Assistant.
    pub fn is_assistant(&self, session_id: &str) -> bool {
        self.session(session_id).is_ok_and(|s| s.project_id == ASSISTANT_PROJECT)
    }

    pub fn remove_project(&self, id: &str) -> Result<()> {
        self.conn.lock().unwrap().execute("DELETE FROM projects WHERE id=?1", [id])?;
        Ok(())
    }

    /// Ce que l'utilisateur a répondu pour les connecteurs que ce projet apporte. La réponse part avec le
    /// projet : un autre dépôt mis au même endroit la redemande.
    pub fn connector_trust(&self, project_id: &str) -> Result<Trust> {
        let c = self.conn.lock().unwrap();
        let answer: Option<String> = c.query_row("SELECT connectors FROM projects WHERE id=?1", [project_id], |r| r.get(0)).optional()?.flatten();
        Ok(match answer.as_deref() {
            Some("allowed") => Trust::Allowed,
            Some("refused") => Trust::Refused,
            _ => Trust::Unanswered,
        })
    }

    pub fn trust_connectors(&self, project_id: &str, allow: bool) -> Result<()> {
        let answer = if allow { "allowed" } else { "refused" };
        self.conn.lock().unwrap().execute("UPDATE projects SET connectors=?2 WHERE id=?1", params![project_id, answer])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La question des connecteurs a une réponse par projet, qui survit à un redémarrage et part avec lui.
    #[test]
    fn the_answer_about_connectors_is_kept_per_project() {
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("test.db")).unwrap();
        let (a, b) = (store.add_project("/tmp/a").unwrap().id, store.add_project("/tmp/b").unwrap().id);
        store.trust_connectors(&a, true).unwrap();
        let store = Store::open(&dir.join("test.db")).unwrap();
        assert_eq!((store.connector_trust(&a).unwrap(), store.connector_trust(&b).unwrap()), (Trust::Allowed, Trust::Unanswered));
        store.trust_connectors(&a, false).unwrap();
        assert_eq!(store.connector_trust(&a).unwrap(), Trust::Refused);
        store.remove_project(&a).unwrap();
        let again = store.add_project("/tmp/a").unwrap().id;
        assert_eq!(store.connector_trust(&again).unwrap(), Trust::Unanswered);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_assistant_project_is_hidden_and_kept() {
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let code = store.add_project(dir.to_str().unwrap()).unwrap();
        let a = store.assistant_project(&dir.join("assistant")).unwrap();
        assert_eq!(a.id, ASSISTANT_PROJECT);
        assert!(dir.join("assistant").is_dir());
        // Absent de la liste des projets ; un second appel le retrouve, même déplacé.
        assert_eq!(store.projects().unwrap().iter().map(|p| &p.id).collect::<Vec<_>>(), [&code.id]);
        let moved = store.assistant_project(&dir.join("ailleurs")).unwrap();
        assert!(moved.path.ends_with("ailleurs"));
        let chat = store.create_session(ASSISTANT_PROJECT).unwrap();
        let work = store.create_session(&code.id).unwrap();
        assert!(store.is_assistant(&chat.id) && !store.is_assistant(&work.id));
        // Une conversation se nomme d'après son premier message, comme une session.
        assert_eq!(chat.title, "Nouvelle conversation");
        assert!(store.maybe_set_title(&chat.id, "Menus de la semaine", &[]).unwrap());
        assert_eq!(store.session(&chat.id).unwrap().title, "Menus de la semaine");
        std::fs::remove_dir_all(&dir).ok();
    }
}
