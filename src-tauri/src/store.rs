use crate::types::*;
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::Mutex;

/// Id du projet caché des conversations de l'Assistant (voir `Store::assistant_project`).
pub const ASSISTANT_PROJECT: &str = "assistant";

/// Titre d'une session tant que son premier message ne l'a pas nommée.
const UNTITLED: &str = "Nouvelle session";
/// Pareil pour une conversation de l'Assistant.
const UNTITLED_CHAT: &str = "Nouvelle conversation";

/// Qui a parlé en dernier dans une session.
#[derive(Debug, PartialEq)]
pub enum LastWord {
    Nobody,
    User,
    Agent(String),
}

pub struct Store {
    conn: Mutex<Connection>,
}

fn now() -> i64 {
    crate::clock::now_ms()
}

/// Une session trouvée par le texte d'un de ses messages.
#[derive(Debug, serde::Serialize)]
pub struct MessageHit {
    pub session_id: String,
    /// Le passage autour du premier mot cherché.
    pub snippet: String,
    pub by_user: bool,
}

/// Minuscules sans accents, caractère pour caractère : « Réglages » se cherche comme « reglages ».
fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'ç' => 'c',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            c => c,
        })
        .collect()
}

/// Une ligne d'environ 120 caractères de `content` autour de `word` (déjà plié par `fold`).
fn snippet(content: &str, word: &str) -> String {
    let chars: Vec<char> = content.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).collect();
    let folded: Vec<char> = chars.iter().flat_map(|c| fold(&c.to_string()).chars().next()).collect();
    let needle: Vec<char> = word.chars().collect();
    let at = folded.windows(needle.len().max(1)).position(|w| w == needle.as_slice()).unwrap_or(0);
    let (start, end) = (at.saturating_sub(40), (at + 80).min(chars.len()));
    let text: String = chars[start..end].iter().collect();
    format!("{}{}{}", if start > 0 { "…" } else { "" }, text.trim(), if end < chars.len() { "…" } else { "" })
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA foreign_keys=ON;
             CREATE TABLE IF NOT EXISTS projects(
                id TEXT PRIMARY KEY, name TEXT NOT NULL, path TEXT NOT NULL UNIQUE,
                created_at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS sessions(
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
                title TEXT NOT NULL, plan TEXT NOT NULL DEFAULT '[]',
                created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS messages(
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                parent TEXT, body TEXT NOT NULL);
             CREATE INDEX IF NOT EXISTS messages_session ON messages(session_id, id);
             CREATE TABLE IF NOT EXISTS kv(key TEXT PRIMARY KEY, value TEXT NOT NULL);",
        )?;
        conn.execute_batch(crate::index::SCHEMA)?;
        // Migrations : colonnes ajoutées après la première version.
        let cols: Vec<String> = conn
            .prepare("PRAGMA table_info(sessions)")?
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<Result<_, _>>()?;
        for col in ["worktree", "branch", "base", "permission_mode", "supervisor", "supervision_off", "agent", "agent_started", "batch", "pins", "carried_files", "continued_from"] {
            if !cols.iter().any(|c| c == col) {
                conn.execute(&format!("ALTER TABLE sessions ADD COLUMN {col} TEXT"), [])?;
            }
        }
        if !cols.iter().any(|c| c == "work_ms") {
            conn.execute("ALTER TABLE sessions ADD COLUMN work_ms INTEGER NOT NULL DEFAULT 0", [])?;
        }
        Ok(Self { conn: Mutex::new(conn) })
    }

    /// Accès direct à la connexion, pour les modules qui ont leurs propres tables (index).
    pub fn with_conn<R>(&self, f: impl FnOnce(&Connection) -> Result<R>) -> Result<R> {
        let c = self.conn.lock().unwrap();
        f(&c)
    }

    // ---------- réglages ----------

    pub fn settings(&self) -> Result<Settings> {
        let c = self.conn.lock().unwrap();
        let v: Option<String> = c
            .query_row("SELECT value FROM kv WHERE key='settings'", [], |r| r.get(0))
            .optional()?;
        Ok(v.and_then(|s| serde_json::from_str(&s).ok()).map(Settings::from_json).unwrap_or_default())
    }

    pub fn save_settings(&self, s: &Settings) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT INTO kv(key, value) VALUES('settings', ?1)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![serde_json::to_string(s)?],
        )?;
        Ok(())
    }

    /// Valeur enregistrée sous `key` (hors réglages).
    pub fn kv_get(&self, key: &str) -> Result<Option<String>> {
        let c = self.conn.lock().unwrap();
        Ok(c.query_row("SELECT value FROM kv WHERE key=?1", [key], |r| r.get(0)).optional()?)
    }

    pub fn kv_set(&self, key: &str, value: &str) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT INTO kv(key, value) VALUES(?1, ?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    // ---------- projets ----------

    /// Projets de l'utilisateur, sans celui de l'Assistant.
    pub fn projects(&self) -> Result<Vec<Project>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT id, name, path, created_at FROM projects WHERE id != ?1 ORDER BY name COLLATE NOCASE")?;
        let rows = st.query_map([ASSISTANT_PROJECT], |r| {
            Ok(Project { id: r.get(0)?, name: r.get(1)?, path: r.get(2)?, created_at: r.get(3)?, is_git: false })
        })?;
        let mut v: Vec<Project> = rows.collect::<Result<_, _>>()?;
        for p in &mut v {
            p.is_git = Path::new(&p.path).join(".git").exists();
        }
        Ok(v)
    }

    pub fn project(&self, id: &str) -> Result<Project> {
        let c = self.conn.lock().unwrap();
        let mut p = c
            .query_row("SELECT id, name, path, created_at FROM projects WHERE id=?1", [id], |r| {
                Ok(Project { id: r.get(0)?, name: r.get(1)?, path: r.get(2)?, created_at: r.get(3)?, is_git: false })
            })
            .optional()?
            .ok_or_else(|| anyhow!("projet introuvable"))?;
        p.is_git = Path::new(&p.path).join(".git").exists();
        Ok(p)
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
                drop(c);
                return self.project(&id);
            }
            let p = Project {
                id: uuid::Uuid::new_v4().to_string(),
                name,
                path: path.into(),
                created_at: now(),
                is_git: Path::new(path).join(".git").exists(),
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

    // ---------- sessions ----------

    /// Colonnes lues par `row_session`, dans l'ordre.
    const SESSION_COLS: &str = "id, project_id, title, created_at, updated_at, worktree, branch, base, \
        permission_mode, supervisor, supervision_off, work_ms, agent, agent_started, batch, continued_from";

    /// Un agent CLI donne sa réponse par morceaux, enregistrés un par un : un texte, puis chaque appel
/// d'outil. Pour le modèle local qui reprend la conversation, ils redeviennent un seul message
/// suivi des résultats, la forme qu'attendent les serveurs de modèles. L'id gardé est celui du
/// dernier morceau : un résumé qui couvre le message couvre tous ses morceaux.
fn merge_agent_replies(all: Vec<Message>) -> Vec<Message> {
    let mut out: Vec<Message> = Vec::with_capacity(all.len());
    for m in all {
        match out.last_mut() {
            Some(last) if m.role == "assistant" && last.role == "assistant" && m.agent.is_some() && m.agent == last.agent => {
                if !m.content.is_empty() {
                    if !last.content.is_empty() {
                        last.content.push_str("\n\n");
                    }
                    last.content.push_str(&m.content);
                }
                last.tool_calls.extend(m.tool_calls);
                last.db_id = m.db_id;
            }
            _ => out.push(m),
        }
    }
    out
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
            agent: r.get(12)?,
            agent_started: r.get::<_, Option<String>>(13)?.is_some(),
            batch: r.get(14)?,
            continued_from: r.get(15)?,
        })
    }

    pub fn sessions(&self, project_id: &str) -> Result<Vec<Session>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(&format!(
            "SELECT {} FROM sessions WHERE project_id=?1 ORDER BY updated_at DESC",
            Self::SESSION_COLS
        ))?;
        let rows = st.query_map([project_id], Self::row_session)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn session(&self, id: &str) -> Result<Session> {
        let c = self.conn.lock().unwrap();
        c.query_row(&format!("SELECT {} FROM sessions WHERE id=?1", Self::SESSION_COLS), [id], Self::row_session)
        .optional()?
        .ok_or_else(|| anyhow!("session introuvable"))
    }

    pub fn create_session(&self, project_id: &str) -> Result<Session> {
        let t = now();
        let s = Session {
            id: uuid::Uuid::new_v4().to_string(),
            project_id: project_id.into(),
            title: if project_id == ASSISTANT_PROJECT { UNTITLED_CHAT } else { UNTITLED }.into(),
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
            agent: None,
            agent_started: false,
            batch: None,
            continued_from: None,
        };
        self.conn.lock().unwrap().execute(
            "INSERT INTO sessions(id, project_id, title, created_at, updated_at, permission_mode)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
            params![s.id, s.project_id, s.title, s.created_at, s.updated_at, s.permission_mode],
        )?;
        Ok(s)
    }

    pub fn set_worktree(&self, id: &str, worktree: &str, branch: &str, base: &str) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "UPDATE sessions SET worktree=?2, branch=?3, base=?4 WHERE id=?1",
            params![id, worktree, branch, base],
        )?;
        Ok(())
    }

    /// Ajoute la durée d'un tour au temps de travail de la session.
    pub fn add_work(&self, id: &str, ms: i64) -> Result<()> {
        self.conn.lock().unwrap().execute("UPDATE sessions SET work_ms = work_ms + ?2 WHERE id=?1", params![id, ms])?;
        Ok(())
    }

    /// Agent CLI qui pilote la session.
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

    /// Change le moteur de la session : un agent CLI, ou le modèle local (None). `title` : titre
    /// donné à la session si elle n'en a pas encore.
    pub fn set_agent(&self, id: &str, agent: Option<&str>, title: Option<&str>) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute("UPDATE sessions SET agent=?2 WHERE id=?1", params![id, agent])?;
        if let Some(title) = title {
            c.execute("UPDATE sessions SET title=?2 WHERE id=?1 AND title='Nouvelle session'", params![id, title])?;
        }
        Ok(())
    }

    /// Range la session dans un lot (voir `batch.rs`).
    pub fn set_batch(&self, id: &str, batch: &str) -> Result<()> {
        self.conn.lock().unwrap().execute("UPDATE sessions SET batch=?2 WHERE id=?1", params![id, batch])?;
        Ok(())
    }

    /// Les sessions d'un lot, dans l'ordre de leur création.
    pub fn batch_sessions(&self, batch: &str) -> Result<Vec<Session>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(&format!(
            "SELECT {} FROM sessions WHERE batch=?1 ORDER BY created_at, rowid",
            Self::SESSION_COLS
        ))?;
        let rows = st.query_map([batch], Self::row_session)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Le CLI de la session a été lancé : la prochaine fois, on reprend sa conversation.
    pub fn set_agent_started(&self, id: &str) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute("UPDATE sessions SET agent_started='1', updated_at=?2 WHERE id=?1", params![id, now()])?;
        Ok(())
    }

    /// La session a-t-elle déjà des messages (ceux de la boucle de Willy) ?
    pub fn has_messages(&self, id: &str) -> Result<bool> {
        let c = self.conn.lock().unwrap();
        Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE session_id=?1)", [id], |r| r.get(0))?)
    }
    /// Agent CLI qui a échangé le dernier message de la conversation (None : le modèle local, ou
    /// une conversation vide).
    pub fn last_message_agent(&self, id: &str) -> Result<Option<String>> {
        let c = self.conn.lock().unwrap();
        let body: Option<String> = c
            .query_row("SELECT body FROM messages WHERE session_id=?1 AND parent IS NULL ORDER BY id DESC LIMIT 1", [id], |r| r.get(0))
            .optional()?;
        Ok(body.and_then(|b| serde_json::from_str::<Message>(&b).ok()).and_then(|m| m.agent))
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
        let c = self.conn.lock().unwrap();
        c.execute("DELETE FROM sessions WHERE id=?1", [id])?;
        // Les conversations que des agents CLI tenaient pour cette session (`agents/acp.rs`).
        c.execute("DELETE FROM kv WHERE key LIKE ?1", [format!("agent_session:{id}:%")])?;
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
        {
            let c = self.conn.lock().unwrap();
            c.execute(
                "UPDATE sessions SET permission_mode=?1 WHERE permission_mode IS NULL AND id<>?2",
                params![settings.permission_mode, id],
            )?;
            c.execute("UPDATE sessions SET permission_mode=?2 WHERE id=?1", params![id, mode])?;
        }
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
        self.conn.lock().unwrap().execute(
            "UPDATE sessions SET plan=?2 WHERE id=?1",
            params![id, serde_json::to_string(items)?],
        )?;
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
        self.conn.lock().unwrap().execute(
            &format!("UPDATE sessions SET {column}=?2 WHERE id=?1"),
            params![id, serde_json::to_string(items)?],
        )?;
        Ok(())
    }

    // ---------- messages ----------

    /// Enregistre un message et renvoie son id.
    pub fn add_message(&self, session_id: &str, parent: Option<&str>, m: &Message) -> Result<i64> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT INTO messages(session_id, parent, body) VALUES(?1, ?2, ?3)",
            params![session_id, parent, serde_json::to_string(m)?],
        )?;
        let id = c.last_insert_rowid();
        c.execute("UPDATE sessions SET updated_at=?2 WHERE id=?1", params![session_id, now()])?;
        Ok(id)
    }

    /// Historique de l'agent principal tel que le modèle doit le voir : s'il y a eu un
    /// résumé, le dernier résumé suivi des messages qu'il ne couvre pas.
    pub fn history(&self, session_id: &str) -> Result<Vec<Message>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT id, body FROM messages WHERE session_id=?1 AND parent IS NULL ORDER BY id")?;
        let rows = st.query_map([session_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        let mut all: Vec<Message> = Vec::new();
        for row in rows {
            let (id, body) = row?;
            if let Ok(mut m) = serde_json::from_str::<Message>(&body) {
                m.db_id = Some(id);
                all.push(m);
            }
        }
        let all = Self::merge_agent_replies(all);
        let last_summary = all.iter().rposition(|m| m.summary_until.is_some());
        let Some(si) = last_summary else { return Ok(all) };
        let until = all[si].summary_until.unwrap_or(0);
        let mut out = vec![all[si].clone()];
        out.extend(
            all.into_iter()
                .filter(|m| m.is_summary != Some(true) && m.db_id.unwrap_or(0) > until),
        );
        Ok(out)
    }

    /// Le message de l'utilisateur qui est `back` messages avant le dernier (0 = le dernier), avec son
    /// id, s'il a bien le texte attendu (l'interface affiche parfois un message qui n'a jamais été
    /// enregistré). Refuse si un agent CLI a pris part à ce message ou à la suite : il garde sa
    /// propre conversation, que Willy ne peut pas raccourcir.
    pub fn user_message(&self, session_id: &str, back: usize, expected: &str) -> Result<Option<Message>> {
        Self::find_user(&self.conn.lock().unwrap(), session_id, back, expected)
    }

    fn find_user(c: &Connection, session_id: &str, back: usize, expected: &str) -> Result<Option<Message>> {
        let mut st = c.prepare(
            "SELECT id, body FROM messages WHERE session_id=?1 AND parent IS NULL ORDER BY id DESC",
        )?;
        let rows = st.query_map([session_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        let (mut skipped, mut by_agent) = (0, false);
        for row in rows {
            let (id, body) = row?;
            let Ok(mut m) = serde_json::from_str::<Message>(&body) else { continue };
            by_agent |= m.agent.is_some();
            if m.role != "user" || m.is_summary == Some(true) {
                continue;
            }
            if skipped < back {
                skipped += 1;
                continue;
            }
            if m.content != expected {
                return Ok(None);
            }
            if by_agent {
                bail!("Un agent CLI a pris part à ces échanges : ils ne se rembobinent pas.");
            }
            m.db_id = Some(id);
            return Ok(Some(m));
        }
        Ok(None)
    }

    /// Id du dernier message de l'utilisateur dans la session (hors résumés et sous-agents).
    pub fn last_user_id(&self, session_id: &str) -> Result<Option<i64>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT id, body FROM messages WHERE session_id=?1 AND parent IS NULL ORDER BY id DESC")?;
        let rows = st.query_map([session_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (id, body) = row?;
            if serde_json::from_str::<Message>(&body).is_ok_and(|m| m.role == "user" && m.is_summary != Some(true)) {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    /// Retire un message de l'utilisateur (voir `user_message`) et tout ce qui le suit : réponses,
    /// sous-agents, résumés. Le renvoie avec son id, pour le réessayer ou le modifier. Un résumé
    /// retiré ne manque pas : l'historique se relit dans le journal, qui garde les messages qu'il
    /// couvrait.
    pub fn rewind_user(&self, session_id: &str, back: usize, expected: &str) -> Result<Option<Message>> {
        let c = self.conn.lock().unwrap();
        let Some(m) = Self::find_user(&c, session_id, back, expected)? else { return Ok(None) };
        c.execute("DELETE FROM messages WHERE session_id=?1 AND id>=?2", params![session_id, m.db_id])?;
        Ok(Some(m))
    }

    /// Le dernier résumé de la session, s'il y en a un.
    pub fn last_summary(&self, session_id: &str) -> Result<Option<String>> {
        let mut found = None;
        self.update_last_summary(session_id, |content| {
            found = Some(content.to_string());
            content.to_string()
        })?;
        Ok(found)
    }

    /// Copie dans la session `to` les messages de `from` antérieurs au message `before`,
    /// sous-agents compris. Les résumés copiés continuent de couvrir les mêmes messages.
    pub fn copy_messages_before(&self, from: &str, to: &str, before: i64) -> Result<()> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT id, parent, body FROM messages WHERE session_id=?1 AND id<?2 ORDER BY id")?;
        let rows = st.query_map(params![from, before], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, String>(2)?)))?;
        // Ancien id → nouvel id, dans l'ordre : un résumé dit jusqu'à quel id il couvre.
        let mut ids: Vec<(i64, i64)> = Vec::new();
        for row in rows {
            let (id, parent, mut body) = row?;
            if let Ok(mut m) = serde_json::from_str::<Message>(&body)
                && let Some(until) = m.summary_until
            {
                m.summary_until = Some(ids.iter().rev().find(|(old, _)| *old <= until).map_or(0, |(_, new)| *new));
                body = serde_json::to_string(&m)?;
            }
            c.execute("INSERT INTO messages(session_id, parent, body) VALUES(?1, ?2, ?3)", params![to, parent, body])?;
            ids.push((id, c.last_insert_rowid()));
        }
        Ok(())
    }

    /// Sessions dont un message (de l'utilisateur ou du modèle) contient tous les mots de `query`,
    /// sans tenir compte de la casse ni des accents : la plus récente d'abord, un extrait par
    /// session, `limit` au plus.
    pub fn search_messages(&self, query: &str, limit: usize) -> Result<Vec<MessageHit>> {
        let words: Vec<String> = fold(query).split_whitespace().map(String::from).collect();
        let Some(first) = words.first() else { return Ok(Vec::new()) };
        // Tout est relu ici : la base ne sait pas ignorer les accents.
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT session_id, body FROM messages WHERE parent IS NULL ORDER BY id DESC")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut hits: Vec<MessageHit> = Vec::new();
        for row in rows {
            let (session_id, body) = row?;
            if hits.iter().any(|h| h.session_id == session_id) {
                continue;
            }
            let Ok(m) = serde_json::from_str::<Message>(&body) else { continue };
            if !matches!(m.role.as_str(), "user" | "assistant") || m.is_summary == Some(true) {
                continue;
            }
            let folded = fold(&m.content);
            if !words.iter().all(|w| folded.contains(w.as_str())) {
                continue;
            }
            hits.push(MessageHit { session_id, snippet: snippet(&m.content, first), by_user: m.role == "user" });
            if hits.len() >= limit {
                break;
            }
        }
        Ok(hits)
    }

    /// Réécrit le dernier résumé de la session avec `rewrite` (ses passages épinglés ont changé).
    /// Sans effet s'il n'y a pas encore de résumé.
    pub fn update_last_summary(&self, session_id: &str, rewrite: impl FnOnce(&str) -> String) -> Result<()> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT id, body FROM messages WHERE session_id=?1 AND parent IS NULL ORDER BY id DESC")?;
        let rows = st.query_map([session_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (id, body) = row?;
            let Ok(mut m) = serde_json::from_str::<Message>(&body) else { continue };
            if m.is_summary == Some(true) {
                m.content = rewrite(&m.content);
                c.execute("UPDATE messages SET body=?2 WHERE id=?1", params![id, serde_json::to_string(&m)?])?;
                break;
            }
        }
        Ok(())
    }

    /// Tous les messages, sous-agents compris, pour l'affichage.
    pub fn all_messages(&self, session_id: &str) -> Result<Vec<StoredMessage>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT parent, body FROM messages WHERE session_id=?1 ORDER BY id")?;
        let rows = st.query_map([session_id], |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (parent, body) = row?;
            if let Ok(message) = serde_json::from_str(&body) {
                out.push(StoredMessage { parent, message });
            }
        }
        Ok(out)
    }

    /// La conversation d'un sous-agent : les messages rangés sous l'appel `task` qui l'a lancé.
    pub fn messages_under(&self, session_id: &str, parent: &str) -> Result<Vec<Message>> {
        self.bodies("SELECT body FROM messages WHERE session_id=?1 AND parent=?2 ORDER BY id", params![session_id, parent])
    }

    /// Les messages de l'agent principal enregistrés après le message `after` (id), même si un
    /// résumé les a depuis retirés de ce que voit le modèle.
    pub fn messages_after(&self, session_id: &str, after: i64) -> Result<Vec<Message>> {
        self.bodies("SELECT body FROM messages WHERE session_id=?1 AND parent IS NULL AND id>?2 ORDER BY id", params![session_id, after])
    }

    fn bodies(&self, sql: &str, args: impl rusqlite::Params) -> Result<Vec<Message>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare(sql)?;
        let rows = st.query_map(args, |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for body in rows {
            if let Ok(m) = serde_json::from_str(&body?) {
                out.push(m);
            }
        }
        Ok(out)
    }

    /// Qui a parlé en dernier dans la conversation de l'agent principal, et sa réponse si c'est lui.
    pub fn last_word(&self, session_id: &str) -> Result<LastWord> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT body FROM messages WHERE session_id=?1 AND parent IS NULL ORDER BY id DESC")?;
        for body in st.query_map([session_id], |r| r.get::<_, String>(0))? {
            let Ok(m) = serde_json::from_str::<Message>(&body?) else { continue };
            match m.role.as_str() {
                _ if m.is_summary == Some(true) => {}
                "assistant" if !m.content.trim().is_empty() => return Ok(LastWord::Agent(m.content)),
                "user" => return Ok(LastWord::User),
                _ => {}
            }
        }
        Ok(LastWord::Nobody)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_time_and_supervision_are_kept_with_the_session() {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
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
    fn the_assistant_project_is_hidden_and_kept() {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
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

    /// Un agent CLI donne sa réponse par morceaux ; le modèle local qui reprend la conversation la
    /// lit comme une seule réponse suivie de ses résultats. Le fil, lui, garde tout tel quel.
    #[test]
    fn an_agent_reply_reads_as_one_message_in_the_history() {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let s = store.create_session(&project.id).unwrap();
        store.set_agent(&s.id, Some("claude"), None).unwrap();
        let by = |m: Message| Message { agent: Some("claude".into()), ..m };
        let said = |text: &str| Message { role: "assistant".into(), content: text.into(), ..Default::default() };
        let call = |id: &str| Message {
            role: "assistant".into(),
            tool_calls: vec![ToolCall { id: id.into(), name: "read_file".into(), arguments: "{}".into() }],
            ..Default::default()
        };
        for m in [by(Message::user("Lis".into())), by(said("Je lis.")), by(call("t1")), by(call("t2"))] {
            store.add_message(&s.id, None, &m).unwrap();
        }
        store.add_message(&s.id, None, &by(Message::tool_result("t1", "read_file", "a".into(), false))).unwrap();
        store.add_message(&s.id, None, &by(Message::tool_result("t2", "read_file", "b".into(), false))).unwrap();
        let last = store.add_message(&s.id, None, &by(said("Voilà."))).unwrap();
        assert_eq!(store.last_message_agent(&s.id).unwrap().as_deref(), Some("claude"));

        // Retour au modèle local : la session n'a plus d'agent, ses messages gardent leur auteur.
        store.set_agent(&s.id, None, None).unwrap();
        assert_eq!(store.session(&s.id).unwrap().agent, None);
        store.add_message(&s.id, None, &Message::user("Continue".into())).unwrap();
        // Deux réponses du modèle local à la suite ne sont pas fusionnées.
        store.add_message(&s.id, None, &said("Un")).unwrap();
        store.add_message(&s.id, None, &said("Deux")).unwrap();
        assert_eq!(store.last_message_agent(&s.id).unwrap(), None);

        let history = store.history(&s.id).unwrap();
        let shape: Vec<(&str, &str, usize)> =
            history.iter().map(|m| (m.role.as_str(), m.content.as_str(), m.tool_calls.len())).collect();
        assert_eq!(
            shape,
            [
                ("user", "Lis", 0),
                ("assistant", "Je lis.", 2),
                ("tool", "a", 0),
                ("tool", "b", 0),
                ("assistant", "Voilà.", 0),
                ("user", "Continue", 0),
                ("assistant", "Un", 0),
                ("assistant", "Deux", 0),
            ]
        );
        // La réponse fusionnée porte l'id de son dernier morceau.
        assert_eq!(history[1].db_id, Some(last - 3));
        assert_eq!(store.all_messages(&s.id).unwrap().len(), 10);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_first_message_without_text_titles_the_session_after_its_files() {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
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
    fn a_session_keeps_its_agent_and_whether_it_ran() {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let s = store.create_session(&project.id).unwrap();
        assert_eq!((s.agent.as_deref(), s.agent_started), (None, false));
        assert!(!store.has_messages(&s.id).unwrap());
        store.set_agent(&s.id, Some("claude"), Some("Claude Code")).unwrap();
        store.set_agent_started(&s.id).unwrap();
        // Une session déjà nommée garde son titre.
        let named = store.create_session(&project.id).unwrap();
        store.rename_session(&named.id, "Mon titre").unwrap();
        store.set_agent(&named.id, Some("codex"), Some("Codex")).unwrap();
        store.add_message(&named.id, None, &Message::user("bonjour".into())).unwrap();
        drop(store);
        let store = Store::open(&dir.join("t.db")).unwrap();
        let s = store.session(&s.id).unwrap();
        assert_eq!((s.agent.as_deref(), s.agent_started, s.title.as_str()), (Some("claude"), true, "Claude Code"));
        let named = store.session(&named.id).unwrap();
        assert_eq!((named.agent.as_deref(), named.agent_started, named.title.as_str()), (Some("codex"), false, "Mon titre"));
        assert!(store.has_messages(&named.id).unwrap());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rewind_removes_last_exchange_only_when_text_matches() {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let s = store.create_session(&project.id).unwrap();
        let reply = |t: &str| Message { role: "assistant".into(), content: t.into(), ..Default::default() };
        store.add_message(&s.id, None, &Message::user("premier".into())).unwrap();
        store.add_message(&s.id, None, &reply("réponse 1")).unwrap();
        store.add_message(&s.id, None, &Message::user("second".into())).unwrap();
        store.add_message(&s.id, None, &reply("appel d'un sous-agent")).unwrap();
        store.add_message(&s.id, Some("call_1"), &Message::user("tâche du sous-agent".into())).unwrap();
        store.add_message(&s.id, None, &reply("réponse 2")).unwrap();

        // Texte différent : rien n'est retiré.
        assert!(store.rewind_user(&s.id, 0, "autre").unwrap().is_none());
        assert_eq!(store.all_messages(&s.id).unwrap().len(), 6);

        let m = store.rewind_user(&s.id, 0, "second").unwrap().unwrap();
        assert_eq!(m.content, "second");
        let left: Vec<String> = store.all_messages(&s.id).unwrap().into_iter().map(|m| m.message.content).collect();
        assert_eq!(left, ["premier", "réponse 1"]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rewind_reaches_an_older_message_and_drops_the_summaries_made_since() {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let s = store.create_session(&project.id).unwrap();
        let reply = |t: &str| Message { role: "assistant".into(), content: t.into(), ..Default::default() };
        store.add_message(&s.id, None, &Message::user("un".into())).unwrap();
        store.add_message(&s.id, None, &reply("réponse 1")).unwrap();
        store.add_message(&s.id, None, &Message::user("deux".into())).unwrap();
        let covered = store.add_message(&s.id, None, &reply("réponse 2")).unwrap();
        store.add_message(&s.id, None, &crate::compact::summary_message("Résumé.", "", 4, Some(covered))).unwrap();
        store.add_message(&s.id, None, &Message::user("trois".into())).unwrap();
        store.add_message(&s.id, None, &reply("réponse 3")).unwrap();
        assert_eq!(store.history(&s.id).unwrap().len(), 3);

        // Le texte attendu est celui du message visé, pas du dernier.
        assert!(store.rewind_user(&s.id, 1, "trois").unwrap().is_none());
        // Plus de messages de l'utilisateur que la session n'en a : rien.
        assert!(store.rewind_user(&s.id, 3, "un").unwrap().is_none());
        assert_eq!(store.rewind_user(&s.id, 1, "deux").unwrap().unwrap().content, "deux");
        // Le résumé est parti avec la suite : le modèle revoit les messages qu'il couvrait.
        let seen: Vec<String> = store.history(&s.id).unwrap().into_iter().map(|m| m.content).collect();
        assert_eq!(seen, ["un", "réponse 1"]);

        // Un agent CLI a répondu depuis : sa conversation ne se raccourcit pas d'ici.
        store.add_message(&s.id, None, &Message::user("quatre".into())).unwrap();
        store.add_message(&s.id, None, &Message { agent: Some("claude".into()), ..reply("réponse du CLI") }).unwrap();
        store.add_message(&s.id, None, &Message::user("cinq".into())).unwrap();
        assert!(store.rewind_user(&s.id, 1, "quatre").is_err());
        assert!(store.rewind_user(&s.id, 0, "cinq").unwrap().is_some());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_fork_keeps_the_messages_before_and_its_summaries_still_cover_them() {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let (a, b) = (store.create_session(&project.id).unwrap(), store.create_session(&project.id).unwrap());
        store.add_message(&a.id, None, &Message::user("un".into())).unwrap();
        let covered = store.add_message(&a.id, None, &Message::user("deux".into())).unwrap();
        store.add_message(&a.id, None, &crate::compact::summary_message("Résumé.", "", 2, Some(covered))).unwrap();
        store.add_message(&a.id, None, &Message::user("trois".into())).unwrap();
        store.add_message(&a.id, Some("call"), &Message::user("sous-agent".into())).unwrap();
        let cut = store.add_message(&a.id, None, &Message::user("quatre".into())).unwrap();
        store.add_message(&a.id, None, &Message::user("cinq".into())).unwrap();

        store.copy_messages_before(&a.id, &b.id, cut).unwrap();
        // Le modèle voit le résumé puis « trois » : ni ce que le résumé couvre, ni la suite.
        let seen: Vec<String> = store.history(&b.id).unwrap().into_iter().map(|m| m.content).collect();
        assert!(seen.len() == 2 && seen[0].ends_with("Résumé.") && seen[1] == "trois", "{seen:?}");
        assert_eq!(store.all_messages(&b.id).unwrap().len(), 5);
        // L'original n'a pas bougé.
        assert_eq!(store.all_messages(&a.id).unwrap().len(), 7);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn sessions_are_found_by_the_text_of_their_messages() {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let (a, b) = (store.create_session(&project.id).unwrap(), store.create_session(&project.id).unwrap());
        store.add_message(&a.id, None, &Message::user("Ajoute un cache disque aux prévisions météo.".into())).unwrap();
        store.add_message(&a.id, None, &Message::user("Le cache expire trop tôt.".into())).unwrap();
        store.add_message(&b.id, None, &Message::user("Rien à voir.".into())).unwrap();
        store.add_message(&b.id, Some("call"), &Message::user("cache, mais dans un sous-agent".into())).unwrap();

        // Sans casse ni accents, tous les mots, un seul résultat par session (le plus récent).
        let hits = store.search_messages("CACHE", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].session_id.as_str(), hits[0].snippet.as_str(), hits[0].by_user), (a.id.as_str(), "Le cache expire trop tôt.", true));
        assert_eq!(store.search_messages("previsions cache", 10).unwrap().len(), 1);
        assert_eq!(store.search_messages("météo", 10).unwrap().len(), 1);
        assert!(store.search_messages("cache absent", 10).unwrap().is_empty());
        assert!(store.search_messages("  ", 10).unwrap().is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_last_summary_is_rewritten_in_place() {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let s = store.create_session(&project.id).unwrap();
        // Pas encore de résumé : rien à réécrire.
        let last = store.add_message(&s.id, None, &Message::user("un".into())).unwrap();
        store.update_last_summary(&s.id, |_| "ne doit pas servir".into()).unwrap();
        assert_eq!(store.history(&s.id).unwrap()[0].content, "un");

        store.add_message(&s.id, None, &crate::compact::summary_message("Vieux.", "", 1, Some(0))).unwrap();
        store.add_message(&s.id, None, &crate::compact::summary_message("Récent.", "", 1, Some(last))).unwrap();
        store.add_message(&s.id, None, &Message::user("deux".into())).unwrap();
        store.update_last_summary(&s.id, |content| format!("{content} + épingle")).unwrap();
        let seen = store.history(&s.id).unwrap();
        // Seul le dernier résumé change ; il reste un résumé, qui couvre les mêmes messages.
        assert!(seen[0].content.ends_with("Récent. + épingle") && seen[0].is_summary == Some(true), "{}", seen[0].content);
        assert_eq!((seen.len(), seen[1].content.as_str()), (2, "deux"));
        let all: Vec<String> = store.all_messages(&s.id).unwrap().into_iter().map(|m| m.message.content).collect();
        assert!(all[1].ends_with("Vieux."), "{all:?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn pins_are_kept_with_the_session() {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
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
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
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
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let before = crate::clock::now_ms();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let s = store.create_session(&project.id).unwrap();
        let after = crate::clock::now_ms();
        let (kind, created, updated): (String, i64, i64) = store
            .with_conn(|c| {
                Ok(c.query_row(
                    "SELECT typeof(created_at), created_at, updated_at FROM sessions WHERE id=?1",
                    [&s.id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?)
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
