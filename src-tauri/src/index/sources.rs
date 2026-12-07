//! Sources ajoutées à l'index (dossiers ou fichiers hors projet) et état de l'index.

use super::*;

pub(super) fn sources(store: &Store, project_id: &str) -> Result<Vec<String>> {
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
