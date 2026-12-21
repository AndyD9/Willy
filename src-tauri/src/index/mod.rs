//! Index des documents d'un projet : extraction du texte (y compris PDF et DOCX),
//! découpage en extraits, recherche plein texte (SQLite FTS5) et, si un modèle
//! d'embeddings est configuré, recherche par le sens. Les deux sont fusionnées.

use crate::store::Store;
use crate::tools;
use crate::types::Settings;
use anyhow::{anyhow, bail, Result};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

mod embed;
mod extract;
mod search;
mod sources;
mod sync;
#[cfg(test)]
mod tests;

pub use extract::{PDF_COMMAND, extract_text, is_document, print_pdf};
pub use search::{format_hits, search};
pub use sources::{add_source, remove_source, status};
pub use sync::sync;
use embed::*;
use extract::*;
use sources::*;

/// Chemin affiché (au modèle, dans l'interface) : relatif au projet s'il y est, toujours avec des
/// `/`, comme git et l'interface les écrivent, même sous Windows.
pub(super) fn shown_path(path: &Path, root: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    let s = rel.to_string_lossy();
    if cfg!(windows) { s.replace('\\', "/") } else { s.into_owned() }
}

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS doc_sources(
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    path TEXT NOT NULL, PRIMARY KEY(project_id, path));
CREATE TABLE IF NOT EXISTS doc_files(
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    path TEXT NOT NULL, mtime INTEGER NOT NULL, size INTEGER NOT NULL,
    chunks INTEGER NOT NULL DEFAULT 0, error TEXT,
    PRIMARY KEY(project_id, path));
CREATE TABLE IF NOT EXISTS doc_chunks(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    path TEXT NOT NULL, chunk INTEGER NOT NULL, text TEXT NOT NULL, embedding BLOB);
CREATE INDEX IF NOT EXISTS doc_chunks_path ON doc_chunks(project_id, path);
CREATE VIRTUAL TABLE IF NOT EXISTS doc_fts USING fts5(
    path, text, content='doc_chunks', content_rowid='id', tokenize='unicode61 remove_diacritics 2');
CREATE TRIGGER IF NOT EXISTS doc_chunks_ai AFTER INSERT ON doc_chunks BEGIN
    INSERT INTO doc_fts(rowid, path, text) VALUES (new.id, new.path, new.text);
END;
CREATE TRIGGER IF NOT EXISTS doc_chunks_ad AFTER DELETE ON doc_chunks BEGIN
    INSERT INTO doc_fts(doc_fts, rowid, path, text) VALUES('delete', old.id, old.path, old.text);
END;
CREATE TABLE IF NOT EXISTS doc_meta(
    project_id TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    indexed_at INTEGER NOT NULL, embed_model TEXT NOT NULL DEFAULT '');
";

const CHUNK_SIZE: usize = 1400;
const CHUNK_OVERLAP: usize = 200;

#[derive(Clone, Serialize)]
pub struct Progress {
    pub project_id: String,
    pub phase: String,
    pub done: usize,
    pub total: usize,
    pub current: Option<String>,
}

#[derive(Clone, Serialize, Default)]
pub struct Status {
    pub files: i64,
    pub chunks: i64,
    pub embedded: i64,
    pub errors: i64,
    pub indexed_at: Option<i64>,
    pub sources: Vec<String>,
    /// Dernière erreur d'embeddings : la recherche par mots reste disponible.
    pub embed_error: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct Hit {
    pub path: String,
    pub chunk: i64,
    pub text: String,
    /// "mots" (plein texte), "sens" (embeddings) ou "mots+sens".
    pub via: String,
}
