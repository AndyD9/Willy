//! Les tokens qu'une session a demandés à chaque serveur, bot par bot : ce que facture un fournisseur en
//! ligne. Un message effacé ou un appel rejoué a été payé : rien n'est jamais retiré du compte.

use super::*;

pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS spent(
    session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    bot TEXT NOT NULL, server TEXT NOT NULL, model TEXT NOT NULL,
    read INTEGER NOT NULL DEFAULT 0, cached INTEGER NOT NULL DEFAULT 0, written INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(session_id, bot, server, model));";

/// Ce qu'un bot a consommé d'un modèle dans une session, d'après ce que son serveur annonce.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Spent {
    pub bot: String,
    pub server: String,
    pub model: String,
    /// Tokens lus, dont ceux que le serveur avait déjà en cache, et tokens écrits.
    pub read: u64,
    pub cached: u64,
    pub written: u64,
}

impl Store {
    /// Compte un appel au modèle. Faux si le serveur n'a rien annoncé.
    pub fn spend(&self, session: &str, bot: &str, ep: &Endpoint, stats: &Stats) -> Result<bool> {
        if stats.prompt_tokens.is_none() && stats.gen_tokens.is_none() {
            return Ok(false);
        }
        self.conn.lock().unwrap().execute(
            "INSERT INTO spent(session_id, bot, server, model, read, cached, written) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(session_id, bot, server, model) DO UPDATE SET
                read = read + excluded.read, cached = cached + excluded.cached, written = written + excluded.written",
            params![
                session,
                bot,
                ep.server,
                ep.model,
                stats.prompt_tokens.unwrap_or(0) as i64,
                stats.cached_tokens.unwrap_or(0) as i64,
                stats.gen_tokens.unwrap_or(0) as i64
            ],
        )?;
        Ok(true)
    }

    pub fn spent(&self, session: &str) -> Result<Vec<Spent>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT bot, server, model, read, cached, written FROM spent WHERE session_id=?1 ORDER BY rowid")?;
        let count = |r: &rusqlite::Row, i: usize| r.get::<_, i64>(i).map(|n| n as u64);
        let rows = st.query_map([session], |r| {
            Ok(Spent {
                bot: r.get(0)?,
                server: r.get(1)?,
                model: r.get(2)?,
                read: count(r, 3)?,
                cached: count(r, 4)?,
                written: count(r, 5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_add_up_by_bot_and_model_and_leave_with_the_session() {
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let s = store.create_session(&project.id).unwrap();
        let ep = |model: &str| Endpoint { server: "venice".into(), model: model.into(), ..Default::default() };
        let call = |read, cached, written| Stats {
            prompt_tokens: Some(read),
            cached_tokens: cached,
            gen_tokens: Some(written),
            ..Default::default()
        };
        assert!(store.spend(&s.id, "zandoli", &ep("a"), &call(1000, None, 50)).unwrap());
        assert!(store.spend(&s.id, "zandoli", &ep("a"), &call(1200, Some(900), 70)).unwrap());
        assert!(store.spend(&s.id, "zandoli", &ep("b"), &call(10, None, 1)).unwrap());
        assert!(!store.spend(&s.id, "zandoli", &ep("c"), &Stats::default()).unwrap(), "rien d'annoncé, rien de compté");
        let spent = store.spent(&s.id).unwrap();
        assert_eq!(spent.len(), 2);
        assert_eq!((spent[0].model.as_str(), spent[0].read, spent[0].cached, spent[0].written), ("a", 2200, 900, 120));
        store.delete_session(&s.id).unwrap();
        assert!(store.spent(&s.id).unwrap().is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }
}
