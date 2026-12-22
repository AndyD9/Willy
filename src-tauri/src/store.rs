use crate::text::fold;
use crate::mcp::Trust;
use crate::types::*;
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::Mutex;

mod keys;
mod loose;
mod members;
mod proposals;
mod spent;

pub use proposals::{Choice, Plan, Proposal};
pub use spent::Spent;

/// Id du projet caché des conversations de l'Assistant (voir `Store::assistant_project`).
pub const ASSISTANT_PROJECT: &str = "assistant";

/// Titre d'une session tant que son premier message ne l'a pas nommée.
const UNTITLED: &str = "Nouvelle session";
/// Pareil pour une conversation de l'Assistant.
const UNTITLED_CHAT: &str = "Nouvelle conversation";
/// Copie des derniers réglages qui ne se lisaient pas en entier (voir `Store::settings`).
const UNREADABLE_SETTINGS: &str = "settings_illisibles";

/// Qui a parlé en dernier dans une session.
#[derive(Debug, PartialEq)]
pub enum LastWord {
    Nobody,
    User,
    Agent(String),
}

pub struct Store {
    conn: Mutex<Connection>,
    /// Les clés des serveurs déjà lues dans le rangement des secrets, par leur référence (voir `keys.rs`).
    keys: Mutex<keys::Known>,
}

/// Un message tel qu'il est enregistré. Ceux d'avant les bots disent seulement quel agent CLI les a
/// échangés (`agent`), ou rien pour le modèle local : ils reçoivent le bot correspondant.
fn read_message(body: &str) -> serde_json::Result<Message> {
    #[derive(serde::Deserialize)]
    struct Before {
        agent: Option<String>,
    }
    let mut message: Message = serde_json::from_str(body)?;
    if message.bot.is_none() && message.role != "user" {
        let Before { agent } = serde_json::from_str(body)?;
        message.bot = Some(agent.as_deref().map_or(crate::bots::ZABRICO, crate::bots::of_agent).to_string());
    }
    Ok(message)
}

/// La racine d'un dépôt (voir `Project::is_git`). Un fichier `.git` compte : c'est celui d'un worktree.
fn is_git(path: &str) -> bool {
    Path::new(path).join(".git").exists()
}

/// Les colonnes de la table `table`.
fn columns(c: &Connection, table: &str) -> Result<Vec<String>> {
    Ok(c.prepare(&format!("PRAGMA table_info({table})"))?.query_map([], |r| r.get::<_, String>(1))?.collect::<Result<_, _>>()?)
}

/// Ajoute à `table` celles des colonnes texte `cols` qu'elle n'a pas encore (bases d'une version précédente).
fn add_text_columns(c: &Connection, table: &str, cols: &[&str]) -> Result<()> {
    let have = columns(c, table)?;
    for col in cols.iter().filter(|col| !have.iter().any(|h| h == *col)) {
        c.execute(&format!("ALTER TABLE {table} ADD COLUMN {col} TEXT"), [])?;
    }
    Ok(())
}

/// Colonnes lues par `project_row`, dans l'ordre.
const PROJECT_COLS: &str = "id, name, path, created_at, loose";

/// Une ligne `PROJECT_COLS` de la table des projets.
fn project_row(r: &rusqlite::Row) -> rusqlite::Result<Project> {
    let path: String = r.get(2)?;
    let loose = r.get::<_, Option<String>>(4)?.is_some();
    Ok(Project { id: r.get(0)?, name: r.get(1)?, is_git: is_git(&path), path, created_at: r.get(3)?, loose })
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

/// Ajoute un message à la session, qui remonte dans la liste.
fn insert_message(c: &Connection, session_id: &str, parent: Option<&str>, m: &Message) -> Result<i64> {
    c.execute(
        "INSERT INTO messages(session_id, parent, body) VALUES(?1, ?2, ?3)",
        params![session_id, parent, serde_json::to_string(m)?],
    )?;
    let id = c.last_insert_rowid();
    c.execute("UPDATE sessions SET updated_at=?2 WHERE id=?1", params![session_id, now()])?;
    Ok(id)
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
        conn.execute_batch(members::SCHEMA)?;
        members::migrate(&conn)?;
        conn.execute_batch(spent::SCHEMA)?;
        // Migrations : colonnes ajoutées après la première version.
        add_text_columns(&conn, "sessions", &["worktree", "branch", "base", "permission_mode", "supervisor", "supervision_off", "agent", "agent_started", "batch", "pins", "carried_files", "continued_from", "lead", "kind", "overseer"])?;
        if !columns(&conn, "sessions")?.iter().any(|c| c == "work_ms") {
            conn.execute("ALTER TABLE sessions ADD COLUMN work_ms INTEGER NOT NULL DEFAULT 0", [])?;
        }
        add_text_columns(&conn, "projects", &["loose", "connectors"])?;
        conn.execute_batch(proposals::SCHEMA)?;
        let store = Self { conn: Mutex::new(conn), keys: Default::default() };
        let _ = store.move_keys();
        store.adopt_bots()?;
        Ok(store)
    }

    /// Accès direct à la connexion, pour les modules qui ont leurs propres tables (index).
    pub fn with_conn<R>(&self, f: impl FnOnce(&Connection) -> Result<R>) -> Result<R> {
        let c = self.conn.lock().unwrap();
        f(&c)
    }

    /// Plusieurs écritures qui vont ensemble : toutes, ou aucune si l'app s'arrête au milieu.
    fn together<R>(&self, f: impl FnOnce(&Connection) -> Result<R>) -> Result<R> {
        let c = self.conn.lock().unwrap();
        let tx = c.unchecked_transaction()?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    // ---------- réglages ----------

    pub fn settings(&self) -> Result<Settings> {
        let mut settings = match self.kv_get("settings")? {
            Some(saved) => {
                let read = serde_json::from_str::<serde_json::Value>(&saved).ok();
                if !read.as_ref().is_some_and(Settings::reads_whole) {
                    self.set_settings_aside(&saved)?;
                }
                read.map(Settings::from_json).unwrap_or_default()
            }
            None => Settings::default(),
        };
        self.fill_keys(&mut settings);
        Ok(settings)
    }

    /// Garde une copie de réglages qui ne se lisent pas en entier : le prochain enregistrement les remplace.
    fn set_settings_aside(&self, saved: &str) -> Result<()> {
        if self.kv_get(UNREADABLE_SETTINGS)?.as_deref() != Some(saved) {
            eprintln!("une partie des réglages est illisible : copie gardée sous « {UNREADABLE_SETTINGS} » dans la base");
            self.kv_set(UNREADABLE_SETTINGS, saved)?;
        }
        Ok(())
    }

    pub fn save_settings(&self, s: &Settings) -> Result<()> {
        let (before, mut after) = (self.settings()?, s.clone());
        self.forget_former_agents(&before, s)?;
        self.keep_keys(&before, &mut after)?;
        self.kv_set("settings", &serde_json::to_string(&after)?)?;
        self.drop_keys(&before, &after);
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

    // ---------- sessions ----------

    /// Colonnes lues par `row_session`, dans l'ordre.
    const SESSION_COLS: &str = "id, project_id, title, created_at, updated_at, worktree, branch, base, \
        permission_mode, supervisor, supervision_off, work_ms, agent, agent_started, batch, continued_from, lead, kind, overseer";

    /// Lit des sessions : `rest` est la suite de la requête, après `FROM sessions`.
    fn select_sessions(c: &Connection, rest: &str, args: impl rusqlite::Params) -> Result<Vec<Session>> {
        let mut st = c.prepare(&format!("SELECT {}, {}, {}, {} FROM sessions {rest}", Self::SESSION_COLS, members::PRESENT, proposals::ASKED_IN, members::CHOSEN))?;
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

    fn add_session(&self, project_id: &str, room: bool) -> Result<Session> {
        let t = now();
        // L'Assistant est Willy lui-même, quelle que soit l'IA des bots.
        let assistant = project_id == ASSISTANT_PROJECT;
        let lead = if assistant { crate::bots::WILLY.to_string() } else { self.settings()?.default_bot().id.clone() };
        let s = Session {
            id: uuid::Uuid::new_v4().to_string(),
            project_id: project_id.into(),
            title: if room { proposals::ROOM_TITLE } else if assistant { UNTITLED_CHAT } else { UNTITLED }.into(),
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

    /// La session a-t-elle déjà des messages (ceux de la boucle de Willy) ?
    pub fn has_messages(&self, id: &str) -> Result<bool> {
        let c = self.conn.lock().unwrap();
        Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE session_id=?1)", [id], |r| r.get(0))?)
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
        self.together(|c| insert_message(c, session_id, parent, m))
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
            if let Ok(mut m) = read_message(&body) {
                m.db_id = Some(id);
                all.push(m);
            }
        }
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
    /// enregistré). Refuse si un bot présent l'a vu et garde sa propre conversation (agent CLI) :
    /// Willy ne peut pas la raccourcir.
    pub fn user_message(&self, session_id: &str, back: usize, expected: &str) -> Result<Option<Message>> {
        Self::find_user(&self.conn.lock().unwrap(), session_id, back, expected)
    }

    fn find_user(c: &Connection, session_id: &str, back: usize, expected: &str) -> Result<Option<Message>> {
        let mut st = c.prepare(
            "SELECT id, body FROM messages WHERE session_id=?1 AND parent IS NULL ORDER BY id DESC",
        )?;
        let rows = st.query_map([session_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        // Le dernier message qu'un bot présent garde dans sa propre conversation.
        let kept: Option<i64> = c.query_row(
            "SELECT max(seen) FROM session_bots WHERE session_id=?1 AND position IS NOT NULL",
            [session_id],
            |r| r.get(0),
        )?;
        let mut skipped = 0;
        for row in rows {
            let (id, body) = row?;
            let Ok(mut m) = read_message(&body) else { continue };
            if !m.is_from_user() {
                continue;
            }
            if skipped < back {
                skipped += 1;
                continue;
            }
            if m.content != expected {
                return Ok(None);
            }
            if kept.is_some_and(|seen| seen >= id) {
                bail!("Un bot qui garde sa propre mémoire a suivi ces échanges : ils ne se rembobinent pas.");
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
            if read_message(&body).is_ok_and(|m| m.is_from_user()) {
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
        self.together(|c| {
            let Some(m) = Self::find_user(c, session_id, back, expected)? else { return Ok(None) };
            c.execute("DELETE FROM messages WHERE session_id=?1 AND id>=?2", params![session_id, m.db_id])?;
            // Un bot parti qui les avait vus repartira d'une conversation neuve s'il revient.
            c.execute("UPDATE session_bots SET conversation=NULL, seen=NULL WHERE session_id=?1 AND seen>=?2", params![session_id, m.db_id])?;
            Ok(Some(m))
        })
    }

    /// Le dernier résumé de la session, s'il y en a un.
    pub fn last_summary(&self, session_id: &str) -> Result<Option<String>> {
        Ok(Self::find_summary(&self.conn.lock().unwrap(), session_id)?.map(|(_, m)| m.content))
    }

    fn find_summary(c: &Connection, session_id: &str) -> Result<Option<(i64, Message)>> {
        let mut st = c.prepare("SELECT id, body FROM messages WHERE session_id=?1 AND parent IS NULL ORDER BY id DESC")?;
        let rows = st.query_map([session_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (id, body) = row?;
            if let Ok(m) = read_message(&body)
                && m.is_summary == Some(true)
            {
                return Ok(Some((id, m)));
            }
        }
        Ok(None)
    }

    /// Copie dans la session `to` les messages de `from` antérieurs au message `before`,
    /// sous-agents compris. Les résumés copiés continuent de couvrir les mêmes messages.
    pub fn copy_messages_before(&self, from: &str, to: &str, before: i64) -> Result<()> {
        self.together(|c| {
            let mut st = c.prepare("SELECT id, parent, body FROM messages WHERE session_id=?1 AND id<?2 ORDER BY id")?;
            let rows = st.query_map(params![from, before], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, String>(2)?)))?;
            // Ancien id → nouvel id, dans l'ordre : un résumé dit jusqu'à quel id il couvre.
            let mut ids: Vec<(i64, i64)> = Vec::new();
            for row in rows {
                let (id, parent, mut body) = row?;
                if let Ok(mut m) = read_message(&body)
                    && let Some(until) = m.summary_until
                {
                    m.summary_until = Some(ids.iter().rev().find(|(old, _)| *old <= until).map_or(0, |(_, new)| *new));
                    body = serde_json::to_string(&m)?;
                }
                c.execute("INSERT INTO messages(session_id, parent, body) VALUES(?1, ?2, ?3)", params![to, parent, body])?;
                ids.push((id, c.last_insert_rowid()));
            }
            Ok(())
        })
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
            let Ok(m) = read_message(&body) else { continue };
            if !matches!(m.role.as_str(), "user" | "assistant") || m.is_summary == Some(true) {
                continue;
            }
            let folded = fold(&m.content);
            if !words.iter().all(|w| folded.contains(w.as_str())) {
                continue;
            }
            hits.push(MessageHit { session_id, snippet: snippet(&m.content, first), by_user: m.is_from_user() });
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
        if let Some((id, mut m)) = Self::find_summary(&c, session_id)? {
            m.content = rewrite(&m.content);
            c.execute("UPDATE messages SET body=?2 WHERE id=?1", params![id, serde_json::to_string(&m)?])?;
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
            if let Ok(message) = read_message(&body) {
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
            if let Ok(m) = read_message(&body?) {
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
            let Ok(m) = read_message(&body?) else { continue };
            match m.role.as_str() {
                _ if m.is_summary == Some(true) || m.report.is_some() => {}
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
    fn rewind_removes_last_exchange_only_when_text_matches() {
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let s = store.create_session(&project.id).unwrap();
        let reply = |t: &str| Message::assistant(t.into());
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
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let s = store.create_session(&project.id).unwrap();
        let reply = |t: &str| Message::assistant(t.into());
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

        // Un bot qui garde sa propre conversation a répondu depuis : elle ne se raccourcit pas d'ici.
        store.invite(&s.id, "leza").unwrap();
        store.add_message(&s.id, None, &Message::user("quatre".into())).unwrap();
        let told = store.add_message(&s.id, None, &Message { bot: Some("leza".into()), ..reply("réponse du CLI") }).unwrap();
        store.set_conversation(&s.id, "leza", "chez-claude").unwrap();
        store.set_seen(&s.id, "leza", told).unwrap();
        store.add_message(&s.id, None, &Message::user("cinq".into())).unwrap();
        assert!(store.rewind_user(&s.id, 1, "quatre").is_err());
        assert!(store.rewind_user(&s.id, 0, "cinq").unwrap().is_some());
        // Parti, il n'empêche plus rien ; s'il revient, sa conversation repart de zéro.
        store.dismiss(&s.id, "leza").unwrap();
        assert!(store.rewind_user(&s.id, 0, "quatre").unwrap().is_some());
        assert_eq!(store.memory(&s.id, "leza").unwrap().seen, None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_fork_keeps_the_messages_before_and_its_summaries_still_cover_them() {
        let dir = crate::testing::temp_dir();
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
        let dir = crate::testing::temp_dir();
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
        let dir = crate::testing::temp_dir();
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

    /// Un bot d'une version plus récente ou un champ abîmé n'efface pas les autres réglages.
    #[test]
    fn settings_read_in_part_keep_the_rest_and_a_copy() {
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let mut settings = store.settings().unwrap();
        settings.servers[0].base_url = "http://ici:1234/v1".into();
        settings.bots[0].name = "Colibri".into();
        store.save_settings(&settings).unwrap();
        assert!(store.kv_get(UNREADABLE_SETTINGS).unwrap().is_none());

        let mut raw: serde_json::Value = serde_json::from_str(&store.kv_get("settings").unwrap().unwrap()).unwrap();
        raw["bots"].as_array_mut().unwrap().push(serde_json::json!({"id": "futur", "name": "Futur", "engine": {"kind": "inconnu"}}));
        raw["parallel_agents"] = "beaucoup".into();
        store.kv_set("settings", &raw.to_string()).unwrap();
        let read = store.settings().unwrap();
        assert_eq!((read.servers[0].base_url.as_str(), read.bots[0].name.as_str()), ("http://ici:1234/v1", "Colibri"));
        assert!(read.bot("futur").is_none());
        store.save_settings(&read).unwrap();
        assert_eq!(store.kv_get(UNREADABLE_SETTINGS).unwrap(), Some(raw.to_string()));
        std::fs::remove_dir_all(&dir).ok();
    }
}
