//! Les sessions : leur création, leur mode, leur titre, leur plan et ce qui est gardé avec elles.

use super::*;

impl Store {
    /// Colonnes lues par `row_session`, dans l'ordre.
    const SESSION_COLS: &str = "id, project_id, title, created_at, updated_at, worktree, branch, base, \
        permission_mode, supervisor, supervision_off, work_ms, agent, agent_started, batch, continued_from, lead, kind, overseer";

    /// Lit des sessions : `rest` est la suite de la requête, après `FROM sessions`.
    pub(super) fn select_sessions(c: &Connection, rest: &str, args: impl rusqlite::Params) -> Result<Vec<Session>> {
        let mut st = c.prepare(&format!(
            "SELECT {}, {}, {}, {} FROM sessions {rest}",
            Self::SESSION_COLS,
            members::PRESENT,
            proposals::ASKED_IN,
            members::CHOSEN
        ))?;
        let rows = st.query_map(args, Self::row_session)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    fn row_session(r: &rusqlite::Row) -> rusqlite::Result<Session> {
        Ok(Session {
            id: r.get(0)?,
            project_id: r.get(1)?,
            title: r.get(2)?,
            created_at: r.get(3)?,
            updated_at: r.get(4)?,
            worktree: r.get(5)?,
            branch: r.get(6)?,
            base: r.get(7)?,
            permission_mode: r.get(8)?,
            supervisor: r.get(9)?,
            supervision_off: r.get::<_, Option<String>>(10)?.is_some(),
            work_ms: r.get(11)?,
            lead: r.get(16)?,
            room: r.get::<_, Option<String>>(17)?.as_deref() == Some(proposals::ROOM),
            overseer: r.get::<_, Option<String>>(18)?.and_then(|o| serde_json::from_str(&o).ok()),
            bots: serde_json::from_str(&r.get::<_, String>(19)?).unwrap_or_default(),
            asked_in: r.get(20)?,
            models: serde_json::from_str(&r.get::<_, String>(21)?).unwrap_or_default(),
            agent: r.get(12)?,
            agent_started: r.get::<_, Option<String>>(13)?.is_some(),
            batch: r.get(14)?,
            continued_from: r.get(15)?,
        })
    }

    pub fn sessions(&self, project_id: &str) -> Result<Vec<Session>> {
        Self::select_sessions(&self.conn.lock().unwrap(), "WHERE project_id=?1 ORDER BY updated_at DESC", [project_id])
    }

    pub fn session(&self, id: &str) -> Result<Session> {
        Self::select_sessions(&self.conn.lock().unwrap(), "WHERE id=?1", [id])?.pop().ok_or_else(|| anyhow!("session introuvable"))
    }

    /// Une session vide, menée par le bot par défaut ; dans l'Assistant, par Willy.
    pub fn create_session(&self, project_id: &str) -> Result<Session> {
        self.add_session(project_id, false)
    }

    pub(super) fn add_session(&self, project_id: &str, room: bool) -> Result<Session> {
        let t = now();
        // L'Assistant est Willy lui-même, quelle que soit l'IA des bots.
        let assistant = project_id == ASSISTANT_PROJECT;
        let lead = if assistant { crate::bots::WILLY.to_string() } else { self.settings()?.default_bot().id.clone() };
        let s = Session {
            id: uuid::Uuid::new_v4().to_string(),
            project_id: project_id.into(),
            title: if room {
                proposals::ROOM_TITLE
            } else if assistant {
                UNTITLED_CHAT
            } else {
                UNTITLED
            }
            .into(),
            created_at: t,
            updated_at: t,
            worktree: None,
            branch: None,
            base: None,
            // Sans mode propre, la session suit celui des réglages (le dernier choisi).
            permission_mode: None,
            supervisor: None,
            supervision_off: false,
            work_ms: 0,
            lead: Some(lead.clone()),
            bots: vec![lead.clone()],
            agent: None,
            agent_started: false,
            batch: None,
            continued_from: None,
            room,
            overseer: None,
            asked_in: None,
            models: Default::default(),
        };
        self.conn.lock().unwrap().execute(
            "INSERT INTO sessions(id, project_id, title, created_at, updated_at, permission_mode, kind)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![s.id, s.project_id, s.title, s.created_at, s.updated_at, s.permission_mode, room.then_some(proposals::ROOM)],
        )?;
        self.set_lead(&s.id, &lead)?;
        Ok(s)
    }

    pub fn set_worktree(&self, id: &str, worktree: &str, branch: &str, base: &str) -> Result<()> {
        self.conn
            .lock()
            .unwrap()
            .execute("UPDATE sessions SET worktree=?2, branch=?3, base=?4 WHERE id=?1", params![id, worktree, branch, base])?;
        Ok(())
    }

    /// Ajoute la durée d'un tour au temps de travail de la session.
    pub fn add_work(&self, id: &str, ms: i64) -> Result<()> {
        self.conn.lock().unwrap().execute("UPDATE sessions SET work_ms = work_ms + ?2 WHERE id=?1", params![id, ms])?;
        Ok(())
    }

    /// Qui pilote la session.
    pub fn set_supervisor(&self, id: &str, name: &str) -> Result<()> {
        self.conn.lock().unwrap().execute("UPDATE sessions SET supervisor=?2 WHERE id=?1", params![id, name])?;
        Ok(())
    }

    /// `off` : l'utilisateur a repris la main. Enregistré pour tenir après un redémarrage.
    pub fn set_supervision_off(&self, id: &str, off: bool) -> Result<()> {
        let value = off.then_some("1");
        self.conn.lock().unwrap().execute("UPDATE sessions SET supervision_off=?2 WHERE id=?1", params![id, value])?;
        Ok(())
    }

    /// Range la session dans un lot (voir `batch.rs`).
    pub fn set_batch(&self, id: &str, batch: &str) -> Result<()> {
        self.conn.lock().unwrap().execute("UPDATE sessions SET batch=?2 WHERE id=?1", params![id, batch])?;
        Ok(())
    }

    /// Les sessions d'un lot, dans l'ordre de leur création.
    pub fn batch_sessions(&self, batch: &str) -> Result<Vec<Session>> {
        Self::select_sessions(&self.conn.lock().unwrap(), "WHERE batch=?1 ORDER BY created_at, rowid", [batch])
    }

    /// L'agent en terminal de la session a été lancé : la prochaine fois, on reprend sa conversation.
    pub fn set_agent_started(&self, id: &str) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute("UPDATE sessions SET agent_started='1', updated_at=?2 WHERE id=?1", params![id, now()])?;
        Ok(())
    }

    /// Dossier de travail d'une session : son worktree, ou le dossier du projet.
    pub fn session_root(&self, id: &str) -> Result<std::path::PathBuf> {
        let s = self.session(id)?;
        Ok(match s.worktree {
            Some(w) => w.into(),
            None => self.project(&s.project_id)?.path.into(),
        })
    }

    pub fn delete_session(&self, id: &str) -> Result<()> {
        self.conn.lock().unwrap().execute("DELETE FROM sessions WHERE id=?1", [id])?;
        Ok(())
    }

    /// Choisit le mode d'une session ; il devient aussi le mode par défaut des prochaines, sauf
    /// Yolo : une nouvelle session ne doit jamais démarrer en autonome sans qu'on l'ait choisi.
    /// Les sessions qui suivaient l'ancien défaut le gardent : changer de mode dans une
    /// session ne change pas les autres.
    pub fn set_session_mode(&self, id: &str, mode: &str) -> Result<()> {
        if mode == "yolo" {
            return self.pin_session_mode(id, mode);
        }
        let mut settings = self.settings()?;
        self.together(|c| {
            c.execute(
                "UPDATE sessions SET permission_mode=?1 WHERE permission_mode IS NULL AND id<>?2",
                params![settings.permission_mode, id],
            )?;
            c.execute("UPDATE sessions SET permission_mode=?2 WHERE id=?1", params![id, mode])?;
            Ok(())
        })?;
        settings.permission_mode = mode.into();
        self.save_settings(&settings)
    }

    /// Mode de cette session seulement, sans toucher au mode par défaut (`willy run`, Yolo).
    pub fn pin_session_mode(&self, id: &str, mode: &str) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute("UPDATE sessions SET permission_mode=?2 WHERE id=?1", params![id, mode])?;
        Ok(())
    }

    pub fn rename_session(&self, id: &str, title: &str) -> Result<()> {
        self.conn.lock().unwrap().execute("UPDATE sessions SET title=?2 WHERE id=?1", params![id, title])?;
        Ok(())
    }

    /// Donne un titre à la session à partir du premier message, ou du nom de ses pièces
    /// jointes s'il est parti sans texte. Renvoie true si la session n'avait pas encore de titre.
    pub fn maybe_set_title(&self, id: &str, text: &str, attachments: &[String]) -> Result<bool> {
        let line = text.lines().next().unwrap_or("").trim();
        let names = || {
            let name = |p: &String| p.trim_end_matches('/').rsplit('/').next().unwrap_or(p).to_string();
            attachments.iter().map(name).collect::<Vec<_>>().join(", ")
        };
        let title: String = if line.is_empty() { names() } else { line.to_string() }.chars().take(60).collect();
        if title.trim().is_empty() {
            return Ok(false);
        }
        let n = self.conn.lock().unwrap().execute(
            "UPDATE sessions SET title=?2 WHERE id=?1 AND title IN (?3, ?4)",
            params![id, title.trim(), UNTITLED, UNTITLED_CHAT],
        )?;
        Ok(n > 0)
    }

    pub fn plan(&self, id: &str) -> Result<Vec<TodoItem>> {
        let c = self.conn.lock().unwrap();
        let s: String = c.query_row("SELECT plan FROM sessions WHERE id=?1", [id], |r| r.get(0))?;
        Ok(serde_json::from_str(&s).unwrap_or_default())
    }

    pub fn set_plan(&self, id: &str, items: &[TodoItem]) -> Result<()> {
        self.conn.lock().unwrap().execute("UPDATE sessions SET plan=?2 WHERE id=?1", params![id, serde_json::to_string(items)?])?;
        Ok(())
    }

    /// Passages épinglés par l'utilisateur : recopiés tels quels dans chaque résumé du contexte.
    pub fn pins(&self, id: &str) -> Result<Vec<String>> {
        self.string_list(id, "pins")
    }

    pub fn set_pins(&self, id: &str, pins: &[String]) -> Result<()> {
        self.set_string_list(id, "pins", pins)
    }

    /// Fichiers modifiés dans la session dont celle-ci est la suite : son journal ne les contient pas.
    pub fn carried_files(&self, id: &str) -> Result<Vec<String>> {
        self.string_list(id, "carried_files")
    }

    pub fn set_carried_files(&self, id: &str, files: &[String]) -> Result<()> {
        self.set_string_list(id, "carried_files", files)
    }

    /// Note que la session `id` est la suite de `from`.
    pub fn set_continued_from(&self, id: &str, from: &str) -> Result<()> {
        self.conn.lock().unwrap().execute("UPDATE sessions SET continued_from=?2 WHERE id=?1", params![id, from])?;
        Ok(())
    }

    /// Une colonne de `sessions` qui garde une liste de textes en JSON (vide tant qu'elle est NULL).
    /// `column` est un nom fixé dans le code, jamais une saisie.
    fn string_list(&self, id: &str, column: &'static str) -> Result<Vec<String>> {
        let c = self.conn.lock().unwrap();
        let s: Option<String> = c.query_row(&format!("SELECT {column} FROM sessions WHERE id=?1"), [id], |r| r.get(0))?;
        Ok(s.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
    }

    fn set_string_list(&self, id: &str, column: &'static str, items: &[String]) -> Result<()> {
        self.conn
            .lock()
            .unwrap()
            .execute(&format!("UPDATE sessions SET {column}=?2 WHERE id=?1"), params![id, serde_json::to_string(items)?])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_time_and_supervision_are_kept_with_the_session() {
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let s = store.create_session(&project.id).unwrap();
        assert_eq!((s.work_ms, s.supervisor.as_deref(), s.supervision_off), (0, None, false));
        store.add_work(&s.id, 1500).unwrap();
        store.add_work(&s.id, 2500).unwrap();
        store.set_supervisor(&s.id, "Claude Code").unwrap();
        store.set_supervision_off(&s.id, true).unwrap();
        // Relu après réouverture de la base, comme après un redémarrage de l'app.
        drop(store);
        let store = Store::open(&dir.join("t.db")).unwrap();
        let s = store.sessions(&project.id).unwrap().remove(0);
        assert_eq!((s.work_ms, s.supervisor.as_deref(), s.supervision_off), (4000, Some("Claude Code"), true));
        store.set_supervision_off(&s.id, false).unwrap();
        assert!(!store.session(&s.id).unwrap().supervision_off);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_first_message_without_text_titles_the_session_after_its_files() {
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let title = |id: &str| store.session(id).unwrap().title;

        let files = store.create_session(&project.id).unwrap();
        assert!(store.maybe_set_title(&files.id, "  ", &["docs/plan.md".into(), "src/".into()]).unwrap());
        assert_eq!(title(&files.id), "plan.md, src");
        // Le titre ne change plus ensuite.
        assert!(!store.maybe_set_title(&files.id, "Autre chose", &[]).unwrap());

        let text = store.create_session(&project.id).unwrap();
        assert!(store.maybe_set_title(&text.id, "Corrige le bug\nsuite", &["a.rs".into()]).unwrap());
        assert_eq!(title(&text.id), "Corrige le bug");

        let nothing = store.create_session(&project.id).unwrap();
        assert!(!store.maybe_set_title(&nothing.id, "", &[]).unwrap());
        drop(store);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_session_keeps_its_terminal_agent_and_whether_it_ran() {
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let s = store.create_session(&project.id).unwrap();
        assert_eq!((s.agent.as_deref(), s.agent_started), (None, false));
        assert!(!store.has_messages(&s.id).unwrap());
        store.set_terminal_agent(&s.id, "opencode", "OpenCode").unwrap();
        store.set_agent_started(&s.id).unwrap();
        // Une session déjà nommée garde son titre.
        let named = store.create_session(&project.id).unwrap();
        store.rename_session(&named.id, "Mon titre").unwrap();
        store.set_terminal_agent(&named.id, "codex", "Codex").unwrap();
        store.add_message(&named.id, None, &Message::user("bonjour".into())).unwrap();
        drop(store);
        let store = Store::open(&dir.join("t.db")).unwrap();
        let s = store.session(&s.id).unwrap();
        assert_eq!((s.agent.as_deref(), s.agent_started, s.title.as_str()), (Some("opencode"), true, "OpenCode"));
        let named = store.session(&named.id).unwrap();
        assert_eq!((named.agent.as_deref(), named.agent_started, named.title.as_str()), (Some("codex"), false, "Mon titre"));
        assert!(store.has_messages(&named.id).unwrap());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn pins_are_kept_with_the_session() {
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let s = store.create_session(&project.id).unwrap();
        assert!(store.pins(&s.id).unwrap().is_empty());
        store.set_pins(&s.id, &["à garder".into()]).unwrap();
        assert_eq!(store.pins(&s.id).unwrap(), ["à garder"]);
        // Les fichiers hérités d'une session précédente ont leur propre liste.
        assert!(store.carried_files(&s.id).unwrap().is_empty());
        store.set_carried_files(&s.id, &["a.rs".into()]).unwrap();
        assert_eq!((store.carried_files(&s.id).unwrap(), store.pins(&s.id).unwrap().len()), (vec!["a.rs".to_string()], 1));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn changing_one_session_mode_leaves_the_others_alone() {
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let a = store.create_session(&project.id).unwrap();
        let b = store.create_session(&project.id).unwrap();
        let mode = |id: &str| store.session(id).unwrap().permission_mode;
        // Sans choix, les sessions suivent les réglages.
        assert_eq!(mode(&a.id), None);

        store.set_session_mode(&a.id, "full").unwrap();
        assert_eq!(mode(&a.id).as_deref(), Some("full"));
        assert_eq!(mode(&b.id).as_deref(), Some("manual"), "b garde l'ancien défaut");
        assert_eq!(store.settings().unwrap().permission_mode, "full");
        // Une nouvelle session part du dernier mode choisi.
        let c = store.create_session(&project.id).unwrap();
        assert_eq!(mode(&c.id), None);
        // Yolo reste propre à sa session : le défaut ne change pas.
        store.set_session_mode(&c.id, "yolo").unwrap();
        assert_eq!(mode(&c.id).as_deref(), Some("yolo"));
        assert_eq!(store.settings().unwrap().permission_mode, "full");
        // Le mode d'une session lancée par willy run non plus.
        store.pin_session_mode(&b.id, "auto").unwrap();
        assert_eq!(store.settings().unwrap().permission_mode, "full");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Les dates restent des millisecondes UTC en INTEGER, comme du temps de chrono :
    /// une base existante se lit et se trie comme avant.
    #[test]
    fn timestamps_stay_integer_milliseconds() {
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let before = crate::clock::now_ms();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let s = store.create_session(&project.id).unwrap();
        let after = crate::clock::now_ms();
        let (kind, created, updated): (String, i64, i64) = store
            .with_conn(|c| {
                Ok(c.query_row("SELECT typeof(created_at), created_at, updated_at FROM sessions WHERE id=?1", [&s.id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?)
            })
            .unwrap();
        assert_eq!(kind, "integer");
        assert!((before..=after).contains(&created) && created == updated, "{before} {created} {after}");
        assert!((before..=after).contains(&project.created_at));
        // Session écrite par une version avec chrono (7 décembre 2025, 9 h 33 UTC).
        store
            .with_conn(|c| {
                c.execute(
                    "INSERT INTO sessions(id, project_id, title, created_at, updated_at) VALUES('old', ?1, 'ancienne', ?2, ?2)",
                    params![project.id, 1_765_100_000_000_i64],
                )?;
                Ok(())
            })
            .unwrap();
        let sessions = store.sessions(&project.id).unwrap();
        assert_eq!(sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), [s.id.as_str(), "old"]);
        assert_eq!(sessions[1].created_at, 1_765_100_000_000);
        std::fs::remove_dir_all(&dir).ok();
    }
}
