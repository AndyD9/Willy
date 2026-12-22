//! Les messages d'une session : ce que voit le modèle, ce qu'affiche le fil, revenir en arrière,
//! chercher.

use super::*;
use crate::text::fold;

/// Qui a parlé en dernier dans une session.
#[derive(Debug, PartialEq)]
pub enum LastWord {
    Nobody,
    User,
    Agent(String),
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
pub(super) fn insert_message(c: &Connection, session_id: &str, parent: Option<&str>, m: &Message) -> Result<i64> {
    c.execute(
        "INSERT INTO messages(session_id, parent, body) VALUES(?1, ?2, ?3)",
        params![session_id, parent, serde_json::to_string(m)?],
    )?;
    let id = c.last_insert_rowid();
    c.execute("UPDATE sessions SET updated_at=?2 WHERE id=?1", params![session_id, now()])?;
    Ok(id)
}

impl Store {
    /// La session a-t-elle déjà des messages (ceux de la boucle de Willy) ?
    pub fn has_messages(&self, id: &str) -> Result<bool> {
        let c = self.conn.lock().unwrap();
        Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE session_id=?1)", [id], |r| r.get(0))?)
    }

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
}
