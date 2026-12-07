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
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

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
const MAX_TEXT_BYTES: u64 = 2_000_000;
const MAX_DOC_BYTES: u64 = 60_000_000;

const TEXT_EXT: &[&str] = &[
    "md", "markdown", "mdx", "txt", "text", "rst", "org", "adoc", "tex", "csv", "tsv", "json", "jsonl", "yaml",
    "yml", "toml", "ini", "cfg", "conf", "xml", "html", "htm", "rs", "py", "js", "mjs", "cjs", "ts", "tsx", "jsx",
    "go", "java", "kt", "kts", "swift", "c", "h", "cc", "cpp", "hpp", "cs", "rb", "php", "sh", "bash", "zsh",
    "fish", "sql", "css", "scss", "sass", "less", "vue", "svelte", "lua", "r", "dart", "scala", "ex", "exs",
    "erl", "hs", "ml", "clj", "pl", "proto", "graphql", "gql", "tf", "nix", "dockerfile", "make", "cmake",
    "gradle", "ipynb", "log",
];

fn ext(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn is_document(path: &Path) -> bool {
    matches!(ext(path).as_str(), "pdf" | "docx")
}

pub fn is_indexable(path: &Path) -> bool {
    let e = ext(path);
    if e.is_empty() {
        let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        return matches!(name.as_str(), "readme" | "license" | "makefile" | "dockerfile");
    }
    is_document(path) || TEXT_EXT.contains(&e.as_str())
}

// ---------------- extraction ----------------

static XML_TAG: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"<[^>]+>").unwrap());

fn docx_text(path: &Path) -> Result<String> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut xml = String::new();
    zip.by_name("word/document.xml")?.read_to_string(&mut xml)?;
    let xml = xml
        .replace("</w:p>", "\n")
        .replace("<w:tab/>", "\t")
        .replace("<w:br/>", "\n")
        .replace("<w:cr/>", "\n");
    let text = XML_TAG.replace_all(&xml, "");
    Ok(text
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&"))
}

fn pdf_text(path: &Path) -> Result<String> {
    let path = path.to_path_buf();
    // pdf-extract peut paniquer sur des PDF exotiques : on isole.
    match std::panic::catch_unwind(move || pdf_extract::extract_text(&path)) {
        Ok(Ok(t)) => Ok(t),
        Ok(Err(e)) => Err(anyhow!("PDF illisible : {e}")),
        Err(_) => Err(anyhow!("PDF illisible (format non pris en charge)")),
    }
}

/// Texte d'un fichier : texte brut, PDF ou DOCX.
pub fn extract_text(path: &Path) -> Result<String> {
    let size = std::fs::metadata(path)?.len();
    let text = match ext(path).as_str() {
        "pdf" => {
            if size > MAX_DOC_BYTES {
                bail!("fichier trop gros ({} Mo)", size / 1_000_000);
            }
            pdf_text(path)?
        }
        "docx" => docx_text(path)?,
        _ => {
            if size > MAX_TEXT_BYTES {
                bail!("fichier texte trop gros ({} Ko)", size / 1000);
            }
            std::fs::read_to_string(path).map_err(|_| anyhow!("pas un fichier texte UTF-8"))?
        }
    };
    // Nettoyage léger : les PDF produisent souvent beaucoup de lignes vides.
    let mut out = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.lines() {
        let l = line.trim_end();
        if l.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(l);
        out.push('\n');
    }
    Ok(out)
}

fn floor(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Découpe en extraits d'environ `size` caractères, en suivant les lignes, avec un chevauchement.
pub fn chunk(text: &str, size: usize, overlap: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut cur = String::new();
    let push = |cur: &mut String, chunks: &mut Vec<String>| {
        if !cur.trim().is_empty() {
            chunks.push(cur.trim().to_string());
        }
        let start = floor(cur, cur.len().saturating_sub(overlap));
        // On repart au début d'une ligne si possible.
        let tail = &cur[start..];
        let tail = tail.find('\n').map(|i| &tail[i + 1..]).unwrap_or(tail);
        *cur = tail.to_string();
    };
    for line in text.lines() {
        let mut line = line;
        // Lignes très longues (certains PDF) : on les coupe.
        while line.len() > size {
            let cut = floor(line, size);
            let cut = line[..cut].rfind(' ').filter(|i| *i > size / 2).unwrap_or(cut);
            cur.push_str(&line[..cut]);
            cur.push('\n');
            push(&mut cur, &mut chunks);
            line = &line[cut..];
        }
        if cur.len() + line.len() > size && !cur.trim().is_empty() {
            push(&mut cur, &mut chunks);
        }
        cur.push_str(line);
        cur.push('\n');
    }
    if !cur.trim().is_empty() && chunks.last().map(|l| !l.ends_with(cur.trim())).unwrap_or(true) {
        chunks.push(cur.trim().to_string());
    }
    chunks
}

// ---------------- embeddings ----------------

pub fn embeddings_enabled(s: &Settings) -> bool {
    !s.embed_model.trim().is_empty()
}

fn embed_base(s: &Settings) -> String {
    let u = if s.embed_url.trim().is_empty() { s.base_url.trim() } else { s.embed_url.trim() };
    let u = u.trim_end_matches('/');
    // Ollama : l'API compatible OpenAI est sous /v1.
    if s.embed_url.trim().is_empty() && s.provider == "ollama" { format!("{u}/v1") } else { u.to_string() }
}

pub async fn embed(http: &reqwest::Client, s: &Settings, inputs: &[String]) -> Result<Vec<Vec<f32>>> {
    let key = if s.embed_url.trim().is_empty() { s.api_key.trim() } else { s.embed_api_key.trim() };
    let mut req = http
        .post(format!("{}/embeddings", embed_base(s)))
        .json(&json!({ "model": s.embed_model, "input": inputs }));
    if !key.is_empty() {
        req = req.bearer_auth(key);
    }
    let resp = req.send().await?;
    if !resp.status().is_success() {
        let st = resp.status();
        let body = resp.text().await.unwrap_or_default();
        bail!("serveur d'embeddings : {st} {}", body.chars().take(300).collect::<String>());
    }
    let v: Value = resp.json().await?;
    let mut data: Vec<(usize, Vec<f32>)> = v["data"]
        .as_array()
        .ok_or_else(|| anyhow!("réponse d'embeddings inattendue"))?
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let idx = d["index"].as_u64().map(|x| x as usize).unwrap_or(i);
            let vec: Vec<f32> =
                d["embedding"].as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect()).unwrap_or_default();
            (idx, normalize(vec))
        })
        .collect();
    data.sort_by_key(|d| d.0);
    if data.len() != inputs.len() {
        bail!("le serveur d'embeddings a renvoyé {} vecteurs pour {} textes", data.len(), inputs.len());
    }
    Ok(data.into_iter().map(|d| d.1).collect())
}

fn normalize(mut v: Vec<f32>) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 {
        v.iter_mut().for_each(|x| *x /= n);
    }
    v
}

fn to_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn from_blob(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

// ---------------- indexation ----------------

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

pub fn sources(store: &Store, project_id: &str) -> Result<Vec<String>> {
    store.with_conn(|c| {
        let mut st = c.prepare("SELECT path FROM doc_sources WHERE project_id=?1 ORDER BY path")?;
        let rows = st.query_map([project_id], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    })
}

pub fn add_source(store: &Store, project_id: &str, path: &str) -> Result<()> {
    store.with_conn(|c| {
        c.execute("INSERT OR IGNORE INTO doc_sources(project_id, path) VALUES(?1, ?2)", params![project_id, path])?;
        Ok(())
    })
}

pub fn remove_source(store: &Store, project_id: &str, path: &str) -> Result<()> {
    store.with_conn(|c| {
        c.execute("DELETE FROM doc_sources WHERE project_id=?1 AND path=?2", params![project_id, path])?;
        Ok(())
    })
}

pub fn status(store: &Store, project_id: &str) -> Result<Status> {
    let mut s = store.with_conn(|c| {
        let q = |sql: &str| c.query_row(sql, [project_id], |r| r.get::<_, i64>(0));
        Ok(Status {
            files: q("SELECT COUNT(*) FROM doc_files WHERE project_id=?1")?,
            chunks: q("SELECT COUNT(*) FROM doc_chunks WHERE project_id=?1")?,
            embedded: q("SELECT COUNT(*) FROM doc_chunks WHERE project_id=?1 AND embedding IS NOT NULL")?,
            errors: q("SELECT COUNT(*) FROM doc_files WHERE project_id=?1 AND error IS NOT NULL")?,
            indexed_at: c
                .query_row("SELECT indexed_at FROM doc_meta WHERE project_id=?1", [project_id], |r| r.get(0))
                .optional()?,
            sources: vec![],
            embed_error: None,
        })
    })?;
    s.sources = sources(store, project_id)?;
    Ok(s)
}

fn mtime(m: &std::fs::Metadata) -> i64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Liste les fichiers à indexer : le dossier du projet et les sources ajoutées.
fn scan(root: &Path, extra: &[String]) -> Vec<(PathBuf, i64, i64)> {
    let mut out = Vec::new();
    let mut roots = vec![root.to_path_buf()];
    roots.extend(extra.iter().map(PathBuf::from));
    for r in roots {
        if r.is_file() {
            if let Ok(m) = r.metadata() {
                out.push((r.clone(), mtime(&m), m.len() as i64));
            }
            continue;
        }
        let walk = ignore::WalkBuilder::new(&r)
            .hidden(true)
            .filter_entry(|e| e.file_name() != ".git" && e.file_name() != "node_modules" && e.file_name() != "target")
            .build();
        for e in walk.filter_map(|e| e.ok()) {
            if !e.file_type().is_some_and(|t| t.is_file()) || !is_indexable(e.path()) {
                continue;
            }
            if let Ok(m) = e.metadata() {
                out.push((e.path().to_path_buf(), mtime(&m), m.len() as i64));
            }
        }
    }
    out.sort();
    out.dedup_by(|a, b| a.0 == b.0);
    out
}

/// Met l'index à jour (seuls les fichiers nouveaux ou modifiés sont relus).
pub async fn sync(
    store: &Store,
    http: &reqwest::Client,
    settings: &Settings,
    project_id: &str,
    root: &Path,
    progress: &(dyn Fn(Progress) + Send + Sync),
) -> Result<Status> {
    let report = |phase: &str, done: usize, total: usize, current: Option<String>| {
        progress(Progress { project_id: project_id.into(), phase: phase.into(), done, total, current })
    };
    report("scan", 0, 0, None);
    let extra = sources(store, project_id)?;
    let root_buf = root.to_path_buf();
    let files = tokio::task::spawn_blocking(move || scan(&root_buf, &extra)).await?;

    let known: HashMap<String, (i64, i64)> = store.with_conn(|c| {
        let mut st = c.prepare("SELECT path, mtime, size FROM doc_files WHERE project_id=?1")?;
        let rows = st.query_map([project_id], |r| Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?))))?;
        Ok(rows.collect::<Result<_, _>>()?)
    })?;

    // Fichiers disparus.
    let present: std::collections::HashSet<String> = files.iter().map(|f| f.0.to_string_lossy().to_string()).collect();
    let gone: Vec<&String> = known.keys().filter(|k| !present.contains(*k)).collect();
    store.with_conn(|c| {
        for p in &gone {
            c.execute("DELETE FROM doc_chunks WHERE project_id=?1 AND path=?2", params![project_id, p])?;
            c.execute("DELETE FROM doc_files WHERE project_id=?1 AND path=?2", params![project_id, p])?;
        }
        Ok(())
    })?;

    let changed: Vec<&(PathBuf, i64, i64)> = files
        .iter()
        .filter(|(p, m, s)| known.get(&*p.to_string_lossy()) != Some(&(*m, *s)))
        .collect();
    let total = changed.len();
    for (i, (path, m, size)) in changed.into_iter().enumerate() {
        let shown = path.strip_prefix(root).unwrap_or(path).to_string_lossy().to_string();
        report("read", i, total, Some(shown));
        let p = path.clone();
        let extracted = tokio::task::spawn_blocking(move || extract_text(&p)).await?;
        let key = path.to_string_lossy().to_string();
        let (chunks, error) = match extracted {
            Ok(t) => (chunk(&t, CHUNK_SIZE, CHUNK_OVERLAP), None),
            Err(e) => (vec![], Some(format!("{e:#}"))),
        };
        store.with_conn(|c| {
            let tx = c.unchecked_transaction()?;
            tx.execute("DELETE FROM doc_chunks WHERE project_id=?1 AND path=?2", params![project_id, key])?;
            for (n, text) in chunks.iter().enumerate() {
                tx.execute(
                    "INSERT INTO doc_chunks(project_id, path, chunk, text) VALUES(?1, ?2, ?3, ?4)",
                    params![project_id, key, n as i64, text],
                )?;
            }
            tx.execute(
                "INSERT INTO doc_files(project_id, path, mtime, size, chunks, error) VALUES(?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(project_id, path) DO UPDATE SET mtime=excluded.mtime, size=excluded.size,
                 chunks=excluded.chunks, error=excluded.error",
                params![project_id, key, m, size, chunks.len() as i64, error],
            )?;
            tx.commit()?;
            Ok(())
        })?;
    }

    let mut embed_error = None;
    if embeddings_enabled(settings) {
        // Changement de modèle d'embeddings : les anciens vecteurs ne sont plus comparables.
        let previous: Option<String> = store.with_conn(|c| {
            Ok(c.query_row("SELECT embed_model FROM doc_meta WHERE project_id=?1", [project_id], |r| r.get(0))
                .optional()?)
        })?;
        if previous.as_deref().is_some_and(|p| !p.is_empty() && p != settings.embed_model) {
            store.with_conn(|c| {
                c.execute("UPDATE doc_chunks SET embedding=NULL WHERE project_id=?1", [project_id])?;
                Ok(())
            })?;
        }
        let todo: Vec<(i64, String, String)> = store.with_conn(|c| {
            let mut st = c.prepare(
                "SELECT id, path, text FROM doc_chunks WHERE project_id=?1 AND embedding IS NULL ORDER BY id",
            )?;
            let rows = st.query_map([project_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })?;
        let total = todo.len();
        for (b, batch) in todo.chunks(32).enumerate() {
            report("embed", b * 32, total, None);
            let inputs: Vec<String> = batch
                .iter()
                .map(|(_, path, text)| {
                    let name = Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    format!("{name}\n{text}")
                })
                .collect();
            let vectors = match embed(http, settings, &inputs).await {
                Ok(v) => v,
                Err(e) => {
                    embed_error = Some(format!("{e:#}"));
                    break;
                }
            };
            store.with_conn(|c| {
                let tx = c.unchecked_transaction()?;
                for ((id, _, _), v) in batch.iter().zip(vectors) {
                    tx.execute("UPDATE doc_chunks SET embedding=?2 WHERE id=?1", params![id, to_blob(&v)])?;
                }
                tx.commit()?;
                Ok(())
            })?;
        }
    }

    store.with_conn(|c| {
        c.execute(
            "INSERT INTO doc_meta(project_id, indexed_at, embed_model) VALUES(?1, ?2, ?3)
             ON CONFLICT(project_id) DO UPDATE SET indexed_at=excluded.indexed_at, embed_model=excluded.embed_model",
            params![project_id, chrono::Utc::now().timestamp_millis(), settings.embed_model],
        )?;
        Ok(())
    })?;
    report("done", total, total, None);
    let mut st = status(store, project_id)?;
    st.embed_error = embed_error;
    Ok(st)
}

// ---------------- recherche ----------------

#[derive(Clone, Serialize)]
pub struct Hit {
    pub path: String,
    pub chunk: i64,
    pub text: String,
    /// "mots" (plein texte), "sens" (embeddings) ou "mots+sens".
    pub via: String,
}

/// Transforme une question en requête FTS5 : mots significatifs reliés par OR.
fn fts_query(q: &str) -> Option<String> {
    const STOP: &[&str] = &[
        "the", "and", "for", "with", "that", "this", "what", "where", "how", "les", "des", "une", "est", "que",
        "qui", "dans", "pour", "par", "sur", "avec", "pas", "plus", "son", "ses", "aux", "du", "de", "la", "le",
        "un", "et", "en", "au", "a", "is", "of", "to", "in", "on",
    ];
    let words: Vec<String> = q
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2 && !STOP.contains(&w.to_lowercase().as_str()))
        .map(|w| format!("\"{}\"", w.to_lowercase()))
        .collect();
    (!words.is_empty()).then(|| words.join(" OR "))
}

pub async fn search(
    store: &Store,
    http: &reqwest::Client,
    settings: &Settings,
    project_id: &str,
    query: &str,
    limit: usize,
) -> Result<Vec<Hit>> {
    const K: usize = 30;
    let lexical: Vec<i64> = match fts_query(query) {
        Some(q) => store.with_conn(|c| {
            let mut st = c.prepare(
                "SELECT doc_chunks.id FROM doc_fts JOIN doc_chunks ON doc_chunks.id = doc_fts.rowid
                 WHERE doc_fts MATCH ?1 AND doc_chunks.project_id = ?2 ORDER BY doc_fts.rank LIMIT ?3",
            )?;
            let rows = st.query_map(params![q, project_id, K as i64], |r| r.get(0))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })?,
        None => vec![],
    };

    let mut semantic: Vec<i64> = vec![];
    if embeddings_enabled(settings) {
        let has = store.with_conn(|c| {
            Ok(c.query_row(
                "SELECT EXISTS(SELECT 1 FROM doc_chunks WHERE project_id=?1 AND embedding IS NOT NULL)",
                [project_id],
                |r| r.get::<_, bool>(0),
            )?)
        })?;
        let q = if has { embed(http, settings, &[query.to_string()]).await.ok().and_then(|mut v| v.pop()) } else { None };
        if let Some(q) = q {
            let mut scored: Vec<(f32, i64)> = store.with_conn(|c| {
                let mut st =
                    c.prepare("SELECT id, embedding FROM doc_chunks WHERE project_id=?1 AND embedding IS NOT NULL")?;
                let rows = st.query_map([project_id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)))?;
                let mut v = Vec::new();
                for row in rows {
                    let (id, blob) = row?;
                    let e = from_blob(&blob);
                    if e.len() == q.len() {
                        v.push((e.iter().zip(&q).map(|(a, b)| a * b).sum(), id));
                    }
                }
                Ok(v)
            })?;
            scored.sort_by(|a, b| b.0.total_cmp(&a.0));
            semantic = scored.into_iter().take(K).map(|s| s.1).collect();
        }
    }

    // Fusion par rang réciproque (RRF).
    let mut fused: HashMap<i64, (f64, u8)> = HashMap::new();
    for (rank, id) in lexical.iter().enumerate() {
        let e = fused.entry(*id).or_insert((0.0, 0));
        e.0 += 1.0 / (60.0 + rank as f64);
        e.1 |= 1;
    }
    for (rank, id) in semantic.iter().enumerate() {
        let e = fused.entry(*id).or_insert((0.0, 0));
        e.0 += 1.0 / (60.0 + rank as f64);
        e.1 |= 2;
    }
    let mut ranked: Vec<(i64, f64, u8)> = fused.into_iter().map(|(id, (s, f))| (id, s, f)).collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    ranked.truncate(limit);

    let root = store.project(project_id).map(|p| PathBuf::from(p.path)).ok();
    store.with_conn(|c| {
        let mut out = Vec::new();
        for (id, _, flags) in &ranked {
            let (path, chunk, text): (String, i64, String) = c.query_row(
                "SELECT path, chunk, text FROM doc_chunks WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            let shown = match &root {
                Some(r) => Path::new(&path).strip_prefix(r).map(|p| p.to_string_lossy().to_string()).unwrap_or(path),
                None => path,
            };
            let via = match flags {
                1 => "mots",
                2 => "sens",
                _ => "mots+sens",
            };
            out.push(Hit { path: shown, chunk, text, via: via.into() });
        }
        Ok(out)
    })
}

pub fn format_hits(hits: &[Hit]) -> String {
    if hits.is_empty() {
        return "Aucun extrait trouvé. Essaie d'autres mots-clés, ou grep / find_files.".into();
    }
    let mut out = String::new();
    for (i, h) in hits.iter().enumerate() {
        out.push_str(&format!(
            "[{}] {} (extrait {}, trouvé par {})\n{}\n\n",
            i + 1,
            h.path,
            h.chunk + 1,
            h.via,
            tools::clip(&h.text, 1600)
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_cover_text_with_overlap() {
        let text: String = (0..200).map(|i| format!("Ligne numéro {i} avec un peu de texte.\n")).collect();
        let c = chunk(&text, 500, 100);
        assert!(c.len() > 5);
        assert!(c.iter().all(|x| x.len() <= 700));
        assert!(c[0].contains("Ligne numéro 0 "));
        assert!(c.last().unwrap().contains("Ligne numéro 199 "));
        // chevauchement : la dernière ligne d'un extrait réapparaît au début du suivant
        let last_line = c[0].lines().last().unwrap();
        assert!(c[1].contains(last_line));
    }

    #[test]
    fn query_drops_stopwords() {
        assert_eq!(fts_query("Où est la config de la base ?").unwrap(), "\"où\" OR \"config\" OR \"base\"");
    }

    #[test]
    fn full_text_search_with_fts5() {
        let dir = std::env::temp_dir().join(format!("willy-idx-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        std::fs::write(dir.join("docs/deploiement.md"), "# Déploiement\nOn déploie le jeudi sur le serveur Hélios.\n").unwrap();
        std::fs::write(dir.join("docs/equipe.txt"), "L'équipe compte cinq personnes.\n").unwrap();
        std::fs::write(dir.join("image.png"), [0u8, 1, 2]).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let p = store.add_project(dir.to_str().unwrap()).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let settings = Settings::default();
        let st = rt.block_on(sync(&store, &http, &settings, &p.id, &dir, &|_| {})).unwrap();
        assert_eq!(st.files, 2, "le PNG n'est pas indexé");
        // Accents ignorés : « deploie » trouve « déploie ».
        let hits = rt.block_on(search(&store, &http, &settings, &p.id, "quand deploie-t-on helios", 5)).unwrap();
        assert_eq!(hits[0].path, "docs/deploiement.md");
        // Rien n'a changé : pas de relecture ; un fichier supprimé disparaît de l'index.
        std::fs::remove_file(dir.join("docs/equipe.txt")).unwrap();
        let st = rt.block_on(sync(&store, &http, &settings, &p.id, &dir, &|_| {})).unwrap();
        assert_eq!(st.files, 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Génère un PDF et un DOCX avec les outils de macOS, puis teste l'extraction,
    /// et la recherche par le sens si un serveur d'embeddings répond (test_settings).
    #[test]
    #[ignore]
    fn pdf_docx_and_semantic_search() {
        let dir = std::env::temp_dir().join(format!("willy-idx-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "Rapport annuel. Le chiffre d'affaires a progressé de 12 % grâce à l'export.\n").unwrap();
        std::fs::write(dir.join("b.txt"), "Procédure : en cas d'incendie, évacuer par l'escalier nord.\n").unwrap();
        let ok = |c: &mut std::process::Command| c.status().map(|s| s.success()).unwrap_or(false);
        assert!(ok(std::process::Command::new("textutil").args(["-convert", "docx", "a.txt", "-output", "rapport.docx"]).current_dir(&dir)));
        let pdf = std::process::Command::new("cupsfilter").arg("b.txt").current_dir(&dir).output().unwrap();
        std::fs::write(dir.join("securite.pdf"), &pdf.stdout).unwrap();
        std::fs::remove_file(dir.join("a.txt")).unwrap();
        std::fs::remove_file(dir.join("b.txt")).unwrap();

        let docx = extract_text(&dir.join("rapport.docx")).unwrap();
        let pdf = extract_text(&dir.join("securite.pdf")).unwrap();
        println!("DOCX: {docx:?}\nPDF: {pdf:?}");
        assert!(docx.contains("chiffre d'affaires"));
        assert!(pdf.contains("escalier nord"));

        let store = Store::open(&dir.join("t.db")).unwrap();
        let p = store.add_project(dir.to_str().unwrap()).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        let mut settings = crate::types::test_settings();
        settings.embed_model = std::env::var("WILLY_TEST_EMBED_MODEL").unwrap_or_else(|_| settings.model.clone());
        let st = rt.block_on(sync(&store, &http, &settings, &p.id, &dir, &|_| {})).unwrap();
        println!("files={} chunks={} embedded={} embed_error={:?}", st.files, st.chunks, st.embedded, st.embed_error);
        if st.embed_error.is_some() {
            // Pas de serveur d'embeddings : l'index reste utilisable par mots-clés.
            let hits = rt.block_on(search(&store, &http, &settings, &p.id, "escalier incendie", 2)).unwrap();
            assert_eq!(hits[0].path, "securite.pdf");
            assert_eq!(hits[0].via, "mots");
            std::fs::remove_dir_all(&dir).ok();
            return;
        }
        assert_eq!(st.embedded, st.chunks);
        // Aucun mot en commun avec le texte : seule la recherche par le sens peut trouver.
        let hits = rt.block_on(search(&store, &http, &settings, &p.id, "fire safety emergency exit", 2)).unwrap();
        for h in &hits {
            println!("{} via {}", h.path, h.via);
        }
        // Le classement dépend de la qualité du modèle d'embeddings (un vrai modèle
        // d'embeddings met securite.pdf en tête) ; ici on vérifie le mécanisme.
        assert!(hits.iter().any(|h| h.path == "securite.pdf" && h.via == "sens"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
