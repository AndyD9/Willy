//! Mise à jour de l'index : parcours des fichiers, extraits des fichiers modifiés, embeddings.

use super::*;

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
        let tx = c.unchecked_transaction()?;
        for p in &gone {
            tx.execute("DELETE FROM doc_chunks WHERE project_id=?1 AND path=?2", params![project_id, p])?;
            tx.execute("DELETE FROM doc_files WHERE project_id=?1 AND path=?2", params![project_id, p])?;
        }
        tx.commit()?;
        Ok(())
    })?;

    let changed: Vec<&(PathBuf, i64, i64)> = files
        .iter()
        .filter(|(p, m, s)| known.get(&*p.to_string_lossy()) != Some(&(*m, *s)))
        .collect();
    let total = changed.len();
    for (i, (path, m, size)) in changed.into_iter().enumerate() {
        let shown = shown_path(path, root);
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
        if previous.as_deref().is_some_and(|p| !p.is_empty() && p != settings.endpoint(crate::types::RoleName::Embed).model) {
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

    // Sans embeddings, les vecteurs déjà calculés restent : le nom de leur modèle aussi, pour les refaire
    // si un autre est choisi plus tard.
    store.with_conn(|c| {
        c.execute(
            "INSERT INTO doc_meta(project_id, indexed_at, embed_model) VALUES(?1, ?2, ?3)
             ON CONFLICT(project_id) DO UPDATE SET indexed_at=excluded.indexed_at,
             embed_model=coalesce(nullif(excluded.embed_model, ''), doc_meta.embed_model)",
            params![project_id, crate::clock::now_ms(), settings.endpoint(crate::types::RoleName::Embed).model],
        )?;
        Ok(())
    })?;
    report("done", total, total, None);
    let mut st = status(store, project_id)?;
    st.embed_error = embed_error;
    Ok(st)
}
