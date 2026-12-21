//! Qui est dans une session : ses bots (table `session_bots`), celui qui la mène, et ce que chacun
//! a retenu chez lui quand il garde sa propre conversation (agents CLI).

use super::*;
use crate::bots;

/// Un bot présent dans une session, ou qui l'a été (`position` NULL) : sa conversation reste connue
/// s'il revient, et le modèle choisi pour lui ici (`model`, `server`) aussi.
pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS session_bots(
    session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    bot TEXT NOT NULL,
    position INTEGER,
    conversation TEXT,
    seen INTEGER,
    model TEXT,
    server TEXT,
    PRIMARY KEY(session_id, bot));";

/// Colonnes ajoutées à `session_bots` après sa première version.
pub fn migrate(c: &Connection) -> Result<()> {
    let cols: Vec<String> = c.prepare("PRAGMA table_info(session_bots)")?.query_map([], |r| r.get::<_, String>(1))?.collect::<Result<_, _>>()?;
    for col in ["model", "server"] {
        if !cols.iter().any(|c| c == col) {
            c.execute(&format!("ALTER TABLE session_bots ADD COLUMN {col} TEXT"), [])?;
        }
    }
    Ok(())
}

/// Les bots présents d'une session, en JSON (sous-requête de `SESSION_COLS`).
pub const PRESENT: &str = "(SELECT json_group_array(bot) FROM (SELECT bot FROM session_bots \
    WHERE session_id=sessions.id AND position IS NOT NULL ORDER BY position))";

/// Les modèles choisis dans la session, par bot, en JSON (sous-requête de `SESSION_COLS`).
pub const CHOSEN: &str = "(SELECT json_group_object(bot, json_object('server', coalesce(server, ''), 'model', model)) \
    FROM session_bots WHERE session_id=sessions.id AND model IS NOT NULL)";

/// Ce qu'un bot garde de la session de son côté.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Memory {
    /// Id de sa conversation chez le CLI ; None tant qu'il n'en a pas ouvert.
    pub conversation: Option<String>,
    /// Dernier message de la session qu'il connaît.
    pub seen: Option<i64>,
}

fn join(c: &Connection, session: &str, bot: &str) -> Result<()> {
    c.execute(
        "INSERT INTO session_bots(session_id, bot, position)
         VALUES(?1, ?2, (SELECT coalesce(max(position), -1) + 1 FROM session_bots WHERE session_id=?1))
         ON CONFLICT(session_id, bot) DO UPDATE SET position=coalesce(position, excluded.position)",
        params![session, bot],
    )?;
    Ok(())
}

impl Store {
    /// Le bot principal de la session, ajouté aux présents s'il n'y était pas. La session ne dépend
    /// plus d'un agent en terminal.
    pub fn set_lead(&self, id: &str, bot: &str) -> Result<()> {
        self.together(|c| lead(c, id, bot))
    }

    /// Ce bot mène la session, encore vide, et il y est seul.
    pub fn choose_only(&self, id: &str, bot: &str) -> Result<()> {
        self.together(|c| {
            c.execute("DELETE FROM session_bots WHERE session_id=?1", [id])?;
            lead(c, id, bot)
        })
    }

    pub fn invite(&self, id: &str, bot: &str) -> Result<()> {
        join(&self.conn.lock().unwrap(), id, bot)
    }

    /// Retire un bot de la session. Le bot principal y reste : il faut d'abord en choisir un autre.
    pub fn dismiss(&self, id: &str, bot: &str) -> Result<()> {
        if self.session(id)?.lead.as_deref() == Some(bot) {
            bail!("Le bot principal ne quitte pas la session : donne d'abord le clavier à un autre.");
        }
        self.conn.lock().unwrap().execute("UPDATE session_bots SET position=NULL WHERE session_id=?1 AND bot=?2", params![id, bot])?;
        Ok(())
    }

    /// Confie la session à un agent CLI qui n'a que son terminal : les bots la quittent. `title` :
    /// titre donné à la session si elle n'en a pas encore.
    pub fn set_terminal_agent(&self, id: &str, agent: &str, title: &str) -> Result<()> {
        self.together(|c| {
            c.execute("UPDATE sessions SET agent=?2, lead=NULL WHERE id=?1", params![id, agent])?;
            c.execute("UPDATE session_bots SET position=NULL WHERE session_id=?1", [id])?;
            c.execute("UPDATE sessions SET title=?2 WHERE id=?1 AND title=?3", params![id, title, UNTITLED])?;
            Ok(())
        })
    }

    /// Les réglages vus de cette session : ses bots y ont le modèle qu'elle leur a choisi.
    pub fn session_settings(&self, id: &str) -> Result<Settings> {
        Ok(self.settings()?.in_session(&self.session(id)?))
    }

    /// Le modèle de ce bot dans cette session seulement ; None : celui de ses réglages.
    pub fn set_session_model(&self, id: &str, bot: &str, chosen: Option<&SessionModel>) -> Result<()> {
        if choose(&self.conn.lock().unwrap(), id, bot, chosen)? == 0 {
            bail!("{bot} n'est pas dans cette session.");
        }
        Ok(())
    }

    pub fn memory(&self, id: &str, bot: &str) -> Result<Memory> {
        let c = self.conn.lock().unwrap();
        let found = c
            .query_row("SELECT conversation, seen FROM session_bots WHERE session_id=?1 AND bot=?2", params![id, bot], |r| {
                Ok(Memory { conversation: r.get(0)?, seen: r.get(1)? })
            })
            .optional()?;
        Ok(found.unwrap_or_default())
    }

    /// Le bot ouvre une conversation pour cette session : elle ne sait encore rien de ce qui précède.
    pub fn set_conversation(&self, id: &str, bot: &str, conversation: &str) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "UPDATE session_bots SET conversation=?3, seen=NULL WHERE session_id=?1 AND bot=?2",
            params![id, bot, conversation],
        )?;
        Ok(())
    }

    /// Un bot qui passe par un autre agent repart sans conversation : la sienne est restée chez l'ancien.
    /// Les modèles choisis pour lui dans les sessions ne valent que pour l'ancien : ils s'effacent aussi.
    pub(super) fn forget_former_agents(&self, before: &Settings, after: &Settings) -> Result<()> {
        let c = self.conn.lock().unwrap();
        for bot in &before.bots {
            if after.bot(&bot.id).and_then(bots::Bot::cli) == bot.cli() {
                continue;
            }
            c.execute("UPDATE session_bots SET model=NULL, server=NULL WHERE bot=?1", [&bot.id])?;
            if bot.cli().is_some() {
                c.execute("UPDATE session_bots SET conversation=NULL, seen=NULL WHERE bot=?1", [&bot.id])?;
            }
        }
        Ok(())
    }

    /// Le bot connaît la session jusqu'à ce message. Sans effet s'il n'a plus de conversation : il a
    /// changé d'agent pendant son tour.
    pub fn set_seen(&self, id: &str, bot: &str, message: i64) -> Result<()> {
        self.conn.lock().unwrap().execute("UPDATE session_bots SET seen=?3 WHERE session_id=?1 AND bot=?2 AND conversation IS NOT NULL", params![id, bot, message])?;
        Ok(())
    }

    /// Donne à la session `to` les bots de `from`, avec leurs modèles mais sans leurs conversations.
    pub fn copy_bots(&self, from: &str, to: &str) -> Result<()> {
        let source = self.session(from)?;
        self.together(|c| {
            c.execute("DELETE FROM session_bots WHERE session_id=?1", [to])?;
            for bot in &source.bots {
                join(c, to, bot)?;
                choose(c, to, bot, source.models.get(bot))?;
            }
            if let Some(bot) = &source.lead {
                lead(c, to, bot)?;
            }
            Ok(())
        })
    }

    /// Les conversations de l'Assistant ouvertes avant d'être à Willy étaient menées par Zabrico.
    fn assistant_speaks_as_willy(&self) -> Result<()> {
        let c = self.conn.lock().unwrap();
        let own = "(SELECT id FROM sessions WHERE project_id=?1)";
        c.execute(&format!("UPDATE session_bots SET bot=?2 WHERE bot=?3 AND session_id IN {own}"), params![ASSISTANT_PROJECT, bots::WILLY, bots::ZABRICO])?;
        c.execute("UPDATE sessions SET lead=?2 WHERE project_id=?1 AND lead=?3", params![ASSISTANT_PROJECT, bots::WILLY, bots::ZABRICO])?;
        Ok(())
    }

    /// Les sessions d'avant les bots en reçoivent : celui de leur moteur les mène, et les agents CLI
    /// qui y ont pris part gardent leur conversation. Sans effet sur les sessions déjà passées.
    pub(super) fn adopt_bots(&self) -> Result<()> {
        let old: Vec<(String, Option<String>, bool)> = {
            let c = self.conn.lock().unwrap();
            let mut st = c.prepare("SELECT id, agent, agent_started IS NOT NULL FROM sessions WHERE lead IS NULL")?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect::<Result<_, _>>()?
        };
        let mut settings = self.settings()?;
        for (session, agent, started) in old {
            // Seuls Claude Code et Gemini CLI répondaient alors dans le fil ; un autre agent garde sa session
            // en terminal, même s'il a appris à y répondre depuis.
            if let Some(a) = &agent
                && (!["claude", crate::agents::RETIRED].contains(&a.as_str()) || settings.agent(a).is_none_or(|a| a.chat.is_empty()))
            {
                continue;
            }
            let mut authors: Vec<(String, Option<i64>)> = self.with_conn(|c| {
                let mut st = c.prepare(
                    "SELECT json_extract(body, '$.agent') AS by, max(id) FROM messages
                     WHERE session_id=?1 AND parent IS NULL AND json_valid(body) AND by IS NOT NULL GROUP BY by",
                )?;
                let rows = st.query_map([&session], |r| Ok((r.get(0)?, r.get(1)?)))?;
                Ok(rows.collect::<Result<_, _>>()?)
            })?;
            if let Some(a) = &agent
                && !authors.iter().any(|(by, _)| by == a)
            {
                authors.push((a.clone(), None));
            }
            // Leurs bots d'abord : une session adoptée n'est plus relue, elle ne doit pas en nommer d'inconnus.
            let mut added = false;
            for (by, _) in &authors {
                if settings.bot(bots::of_agent(by)).is_none()
                    && let Some(own) = settings.agent(by).map(bots::Bot::for_agent)
                {
                    settings.bots.push(own);
                    added = true;
                }
            }
            if added {
                self.save_settings(&settings)?;
            }
            // La session et les conversations de ses bots passent ensemble : sans elles, Claude Code
            // aurait tout oublié.
            self.together(|c| {
                lead(c, &session, agent.as_deref().map_or(bots::ZABRICO, bots::of_agent))?;
                for (by, seen) in &authors {
                    let bot = bots::of_agent(by);
                    join(c, &session, bot)?;
                    // Claude Code tenait la sienne sous l'id de la session ; les agents ACP donnaient le leur.
                    let key = format!("agent_session:{session}:{by}");
                    let own: Option<String> = c.query_row("SELECT value FROM kv WHERE key=?1", [&key], |r| r.get(0)).optional()?;
                    let conversation = own.or_else(|| (by == "claude" && started).then(|| session.clone()));
                    c.execute(
                        "UPDATE session_bots SET conversation=?3, seen=?4 WHERE session_id=?1 AND bot=?2",
                        params![session, bot, conversation, seen],
                    )?;
                    c.execute("DELETE FROM kv WHERE key=?1", [&key])?;
                }
                Ok(())
            })?;
        }
        self.assistant_speaks_as_willy()?;
        // L'agent retiré ne reste que s'il a déjà pris part à une conversation.
        let retired = crate::agents::RETIRED;
        if settings.bot(retired).is_none() && settings.agent(retired).is_some() {
            settings.agents.retain(|a| a.id != retired);
            self.save_settings(&settings)?;
        }
        Ok(())
    }
}

/// Écrit le modèle d'un bot dans une session ; un nom vide l'efface. Renvoie le nombre de lignes touchées.
fn choose(c: &Connection, id: &str, bot: &str, chosen: Option<&SessionModel>) -> Result<usize> {
    let (server, model) = chosen.map(|m| (m.server.as_str(), m.model.trim())).filter(|(_, m)| !m.is_empty()).unzip();
    Ok(c.execute(
        "UPDATE session_bots SET model=?3, server=?4 WHERE session_id=?1 AND bot=?2",
        params![id, bot, model, server.filter(|s| !s.is_empty())],
    )?)
}

fn lead(c: &Connection, id: &str, bot: &str) -> Result<()> {
    join(c, id, bot)?;
    c.execute("UPDATE sessions SET lead=?2, agent=NULL WHERE id=?1", params![id, bot])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ExternalAgent;

    fn store() -> (Store, String, std::path::PathBuf) {
        let dir = crate::testing::temp_dir();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap().id;
        (store, project, dir)
    }

    fn present(store: &Store, id: &str) -> (Option<String>, Vec<String>) {
        let s = store.session(id).unwrap();
        (s.lead, s.bots)
    }

    #[test]
    fn bots_come_and_go_and_the_lead_stays() {
        let (store, project, dir) = store();
        let id = store.create_session(&project).unwrap().id;
        assert_eq!(present(&store, &id), (Some("zabrico".into()), vec!["zabrico".into()]));
        store.set_lead(&id, "leza").unwrap();
        store.invite(&id, "leza").unwrap();
        assert_eq!(present(&store, &id), (Some("leza".into()), vec!["zabrico".into(), "leza".into()]));
        assert!(store.dismiss(&id, "leza").is_err());
        store.set_conversation(&id, "zabrico", "c1").unwrap();
        store.set_seen(&id, "zabrico", 7).unwrap();
        store.dismiss(&id, "zabrico").unwrap();
        assert_eq!(present(&store, &id).1, ["leza"]);
        // Il revient en dernier, avec ce qu'il savait ; une autre conversation repart de rien.
        store.invite(&id, "zabrico").unwrap();
        assert_eq!(present(&store, &id).1, ["leza", "zabrico"]);
        assert_eq!(store.memory(&id, "zabrico").unwrap(), Memory { conversation: Some("c1".into()), seen: Some(7) });
        store.set_conversation(&id, "zabrico", "c2").unwrap();
        assert_eq!(store.memory(&id, "zabrico").unwrap(), Memory { conversation: Some("c2".into()), seen: None });

        // Un agent en terminal prend la session : plus de bots, jusqu'au retour de l'un d'eux.
        store.set_terminal_agent(&id, "codex", "Codex").unwrap();
        assert_eq!(present(&store, &id), (None, vec![]));
        assert_eq!(store.session(&id).unwrap().title, "Codex");
        store.set_lead(&id, "zabrico").unwrap();
        assert_eq!((present(&store, &id), store.session(&id).unwrap().agent), ((Some("zabrico".into()), vec!["zabrico".into()]), None));

        let next = store.create_session(&project).unwrap().id;
        store.set_lead(&id, "leza").unwrap();
        store.set_conversation(&id, "leza", "c3").unwrap();
        store.copy_bots(&id, &next).unwrap();
        assert_eq!(present(&store, &next), present(&store, &id));
        assert_eq!(store.memory(&next, "leza").unwrap(), Memory::default());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_session_chooses_the_model_of_its_bots_for_itself() {
        let (store, project, dir) = store();
        let id = store.create_session(&project).unwrap().id;
        let other = store.create_session(&project).unwrap().id;
        store.invite(&id, "leza").unwrap();
        let opus = SessionModel { server: String::new(), model: "opus".into() };
        let big = SessionModel { server: "venice".into(), model: "grand".into() };
        store.set_session_model(&id, "leza", Some(&opus)).unwrap();
        store.set_session_model(&id, "zabrico", Some(&big)).unwrap();
        assert!(store.set_session_model(&id, "pelikan", Some(&opus)).is_err(), "absent de la session");
        let session = store.session(&id).unwrap();
        assert_eq!((session.models.get("leza"), session.models.get("zabrico")), (Some(&opus), Some(&big)));

        // Ses tours le voient ; les réglages et les autres sessions n'en savent rien.
        let seen = store.session_settings(&id).unwrap();
        assert_eq!(seen.bot("leza").unwrap().cli_model(), Some("opus"));
        assert_eq!(store.settings().unwrap().bot("leza").unwrap().cli_model(), None);
        assert_eq!(store.session_settings(&other).unwrap().bot("leza").unwrap().cli_model(), None);

        // La suite d'une session garde ses modèles ; un nom vide rend celui des réglages.
        let next = store.create_session(&project).unwrap().id;
        store.copy_bots(&id, &next).unwrap();
        assert_eq!(store.session(&next).unwrap().models, session.models);
        store.set_session_model(&id, "leza", Some(&SessionModel::default())).unwrap();
        store.set_session_model(&id, "zabrico", None).unwrap();
        assert!(store.session(&id).unwrap().models.is_empty());

        // Un bot qui change d'agent perd le modèle choisi pour l'ancien.
        let mut settings = store.settings().unwrap();
        settings.bots.iter_mut().find(|b| b.id == "leza").unwrap().engine = bots::Engine::Cli { agent: "codex".into(), model: String::new() };
        store.save_settings(&settings).unwrap();
        assert_eq!(store.session(&next).unwrap().models.keys().collect::<Vec<_>>(), ["zabrico"]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_bot_that_changes_agent_leaves_its_conversation_behind() {
        let (store, project, dir) = store();
        let id = store.create_session(&project).unwrap().id;
        store.set_lead(&id, "leza").unwrap();
        store.set_conversation(&id, "leza", "chez-claude").unwrap();
        store.set_seen(&id, "leza", 7).unwrap();
        let known = store.memory(&id, "leza").unwrap();

        // Un autre modèle du même agent, ou un autre nom : la conversation continue.
        let mut settings = store.settings().unwrap();
        let leza = settings.bots.iter_mut().find(|b| b.id == "leza").unwrap();
        let claude = leza.cli().unwrap().to_string();
        leza.name = "Margouillat".into();
        leza.engine = bots::Engine::Cli { agent: claude, model: "opus".into() };
        store.save_settings(&settings).unwrap();
        assert_eq!(store.memory(&id, "leza").unwrap(), known);

        settings.bots.iter_mut().find(|b| b.id == "leza").unwrap().engine = bots::Engine::Cli { agent: "autre".into(), model: String::new() };
        store.save_settings(&settings).unwrap();
        // La fin d'un tour commencé avant le changement n'y touche pas non plus.
        store.set_seen(&id, "leza", 9).unwrap();
        assert_eq!(store.memory(&id, "leza").unwrap(), Memory::default());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Une nouvelle session revient au bot choisi dans les réglages ; l'Assistant, toujours à Willy, même
    /// ouvert du temps où Zabrico le menait.
    #[test]
    fn a_new_session_goes_to_the_default_bot_and_the_assistant_to_willy() {
        let (store, project, dir) = store();
        let mut settings = store.settings().unwrap();
        settings.default_bot = "leza".into();
        settings.bots[0].engine = bots::Engine::Cli { agent: "claude".into(), model: String::new() };
        store.save_settings(&settings).unwrap();
        let work = store.create_session(&project).unwrap().id;
        assert_eq!(present(&store, &work), (Some("leza".into()), vec!["leza".into()]));
        store.assistant_project(&dir.join("assistant")).unwrap();
        let chat = store.create_session(ASSISTANT_PROJECT).unwrap().id;
        let willy = (Some("willy".to_string()), vec!["willy".to_string()]);
        assert_eq!(present(&store, &chat), willy);
        assert!(settings.known_bot("willy").unwrap().cli().is_none());

        store.choose_only(&chat, "zabrico").unwrap();
        store.choose_only(&work, "zabrico").unwrap();
        drop(store);
        let store = Store::open(&dir.join("t.db")).unwrap();
        assert_eq!(present(&store, &chat), willy);
        assert_eq!(present(&store, &work).0.as_deref(), Some("zabrico"));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Une base d'avant les bots : chaque session est menée par le bot de son moteur, qui reprend sa
    /// conversation là où elle en était.
    #[test]
    fn sessions_from_before_the_bots_are_adopted() {
        let (store, project, dir) = store();
        let ids: Vec<String> = (0..5).map(|_| store.create_session(&project).unwrap().id).collect();
        let [local, claude, back, gemini, codex] = &ids[..] else { panic!() };
        let insert = |session: &str, body: &str| {
            store.with_conn(|c| {
                c.execute("INSERT INTO messages(session_id, body) VALUES(?1, ?2)", params![session, body])?;
                Ok(c.last_insert_rowid())
            })
        };
        insert(local, r#"{"role":"user","content":"a"}"#).unwrap();
        insert(local, r#"{"role":"assistant","content":"b"}"#).unwrap();
        insert(claude, r#"{"role":"user","content":"a","agent":"claude"}"#).unwrap();
        let seen = insert(claude, r#"{"role":"assistant","content":"b","agent":"claude"}"#).unwrap();
        // Claude Code a répondu, puis le modèle local a repris.
        let early = insert(back, r#"{"role":"assistant","content":"b","agent":"claude"}"#).unwrap();
        insert(back, r#"{"role":"assistant","content":"c"}"#).unwrap();
        store.kv_set(&format!("agent_session:{gemini}:gemini"), "chez-gemini").unwrap();
        store
            .with_conn(|c| {
                c.execute_batch("DROP TABLE session_bots; ALTER TABLE sessions DROP COLUMN lead;")?;
                for (id, agent, started) in
                    [(claude, Some("claude"), Some("1")), (back, None, Some("1")), (gemini, Some("gemini"), None), (codex, Some("codex"), Some("1"))]
                {
                    c.execute("UPDATE sessions SET agent=?2, agent_started=?3 WHERE id=?1", params![id, agent, started])?;
                }
                Ok(())
            })
            .unwrap();
        let mut settings = store.settings().unwrap();
        let chat = crate::agents::acp::ACP.to_string();
        settings.agents.push(ExternalAgent { id: "gemini".into(), name: "Gemini CLI".into(), chat, ..Default::default() });
        store.save_settings(&settings).unwrap();
        drop(store);

        for _ in 0..2 {
            // Deux ouvertures : la seconde ne change rien.
            let store = Store::open(&dir.join("t.db")).unwrap();
            assert_eq!(present(&store, local), (Some("zabrico".into()), vec!["zabrico".into()]));
            assert_eq!(present(&store, claude), (Some("leza".into()), vec!["leza".into()]));
            assert_eq!(store.memory(claude, "leza").unwrap(), Memory { conversation: Some(claude.clone()), seen: Some(seen) });
            assert_eq!(present(&store, back), (Some("zabrico".into()), vec!["zabrico".into(), "leza".into()]));
            assert_eq!(store.memory(back, "leza").unwrap().seen, Some(early));
            assert_eq!(present(&store, gemini), (Some("gemini".into()), vec!["gemini".into()]));
            assert_eq!(store.memory(gemini, "gemini").unwrap().conversation.as_deref(), Some("chez-gemini"));
            assert_eq!(store.settings().unwrap().bot_name("gemini"), "Gemini CLI");
            let terminal = store.session(codex).unwrap();
            assert_eq!((terminal.lead, terminal.agent.as_deref(), terminal.agent_started), (None, Some("codex"), true));
            // Les réponses d'avant portent le nom de leur bot.
            let by = |id: &str| store.all_messages(id).unwrap().into_iter().map(|m| m.message.bot).collect::<Vec<_>>();
            assert_eq!(by(local), [None, Some("zabrico".to_string())]);
            assert_eq!(by(claude), [None, Some("leza".to_string())]);
        }
        std::fs::remove_dir_all(&dir).ok();

        // Sans conversation de sa part, l'agent retiré quitte les réglages.
        let (store, _, dir) = self::store();
        store.save_settings(&settings).unwrap();
        drop(store);
        let store = Store::open(&dir.join("t.db")).unwrap();
        assert!(store.settings().unwrap().agent("gemini").is_none());
        std::fs::remove_dir_all(&dir).ok();
    }
}
