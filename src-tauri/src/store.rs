use crate::types::*;
use anyhow::{Result, anyhow, bail};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;
use std::sync::Mutex;

mod keys;
mod loose;
mod members;
mod messages;
mod projects;
mod proposals;
mod sessions;
mod spent;

pub use messages::{LastWord, MessageHit};
pub use proposals::{Choice, Plan, Proposal};
pub use spent::Spent;

use messages::insert_message;

/// Id du projet caché des conversations de l'Assistant (voir `Store::assistant_project`).
pub const ASSISTANT_PROJECT: &str = "assistant";

/// Titre d'une session tant que son premier message ne l'a pas nommée.
const UNTITLED: &str = "Nouvelle session";
/// Pareil pour une conversation de l'Assistant.
const UNTITLED_CHAT: &str = "Nouvelle conversation";
/// Copie des derniers réglages qui ne se lisaient pas en entier (voir `Store::settings`).
const UNREADABLE_SETTINGS: &str = "settings_illisibles";

pub struct Store {
    conn: Mutex<Connection>,
    /// Les clés des serveurs déjà lues dans le rangement des secrets, par leur référence (voir `keys.rs`).
    keys: Mutex<keys::Known>,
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

fn now() -> i64 {
    crate::clock::now_ms()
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
        add_text_columns(
            &conn,
            "sessions",
            &[
                "worktree",
                "branch",
                "base",
                "permission_mode",
                "supervisor",
                "supervision_off",
                "agent",
                "agent_started",
                "batch",
                "pins",
                "carried_files",
                "continued_from",
                "lead",
                "kind",
                "overseer",
            ],
        )?;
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
        c.execute("INSERT INTO kv(key, value) VALUES(?1, ?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![key, value])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
