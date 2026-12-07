//! Recherche : plein texte (FTS5) et par le sens (embeddings), fusionnées par rang réciproque.

use super::*;

/// Transforme une question en requête FTS5 : mots significatifs reliés par OR.
pub(super) fn fts_query(q: &str) -> Option<String> {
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
