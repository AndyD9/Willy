//! Le salon d'un projet, et les sessions que les bots y proposent (voir `room.rs`).

use super::*;
use crate::types::{Outcome, Overseer};
use serde::{Deserialize, Serialize};

/// Valeur de `sessions.kind` pour un salon ; NULL pour une session ordinaire.
pub const ROOM: &str = "room";
pub const ROOM_TITLE: &str = "Salon";

/// `report` : des nouvelles de la session, qui attendent que personne ne parle dans le salon.
pub const SCHEMA: &str = "CREATE UNIQUE INDEX IF NOT EXISTS one_room ON sessions(project_id) WHERE kind='room';
CREATE TABLE IF NOT EXISTS proposals(
    id TEXT PRIMARY KEY,
    room TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    bot TEXT NOT NULL,
    title TEXT NOT NULL,
    task TEXT NOT NULL,
    lead TEXT NOT NULL,
    reviewers TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'open',
    session TEXT REFERENCES sessions(id) ON DELETE SET NULL,
    outcome TEXT,
    files INTEGER,
    report TEXT);
CREATE INDEX IF NOT EXISTS proposals_room ON proposals(room);
CREATE INDEX IF NOT EXISTS proposals_session ON proposals(session);";

/// Le salon d'où vient une session (sous-requête de `SESSION_COLS`).
pub const ASKED_IN: &str = "(SELECT room FROM proposals WHERE session=sessions.id)";

/// Ce que l'utilisateur lance : il peut le retoucher avant.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub title: String,
    /// La demande, telle que la session la reçoit.
    pub task: String,
    /// Le bot qui aura le clavier.
    pub lead: String,
    /// Ceux qui reliront ensuite, dans l'ordre.
    pub reviewers: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    /// L'utilisateur n'a pas encore choisi.
    Open,
    Launched,
    Ignored,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Proposal {
    pub id: String,
    /// Le salon où elle est faite, et le bot qui la fait.
    pub room: String,
    pub bot: String,
    #[serde(flatten)]
    pub plan: Plan,
    pub state: Choice,
    /// La session lancée ; None avant, et une fois supprimée.
    pub session: Option<String>,
    /// Comment elle a fini la dernière fois ; None tant qu'elle n'a pas fini.
    pub outcome: Option<Outcome>,
    /// Fichiers modifiés à ce moment-là, si le projet est sous git.
    pub files: Option<u32>,
}

/// Une valeur d'énumération telle qu'elle est en base.
fn word(value: impl Serialize) -> String {
    serde_json::to_value(value).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
}

fn read<T: for<'a> Deserialize<'a>>(word: String) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(word)).ok()
}

const COLS: &str = "id, room, bot, title, task, lead, reviewers, state, session, outcome, files";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Proposal> {
    Ok(Proposal {
        id: r.get(0)?,
        room: r.get(1)?,
        bot: r.get(2)?,
        plan: Plan {
            title: r.get(3)?,
            task: r.get(4)?,
            lead: r.get(5)?,
            reviewers: serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default(),
        },
        state: read(r.get(7)?).unwrap_or(Choice::Ignored),
        session: r.get(8)?,
        outcome: r.get::<_, Option<String>>(9)?.and_then(read),
        files: r.get(10)?,
    })
}

fn select(c: &Connection, rest: &str, arg: &str) -> Result<Vec<Proposal>> {
    let mut st = c.prepare(&format!("SELECT {COLS} FROM proposals WHERE {rest}"))?;
    let rows = st.query_map([arg], row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

impl Store {
    /// Le salon du projet, s'il a déjà été ouvert.
    pub fn room(&self, project_id: &str) -> Result<Option<Session>> {
        let c = self.conn.lock().unwrap();
        Ok(Self::select_sessions(&c, "WHERE project_id=?1 AND kind='room'", [project_id])?.pop())
    }

    /// Un salon vide pour ce projet, qui n'en a pas.
    pub fn create_room(&self, project_id: &str) -> Result<Session> {
        self.add_session(project_id, true)
    }

    /// Le bot qui lance des sessions sans attendre l'utilisateur ; None : aucun.
    pub fn set_overseer(&self, room: &str, overseer: Option<&Overseer>) -> Result<()> {
        let value = overseer.map(serde_json::to_string).transpose()?;
        self.conn.lock().unwrap().execute("UPDATE sessions SET overseer=?2 WHERE id=?1", params![room, value])?;
        Ok(())
    }

    pub fn add_proposal(&self, p: &Proposal) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "INSERT INTO proposals(id, room, bot, title, task, lead, reviewers) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![p.id, p.room, p.bot, p.plan.title, p.plan.task, p.plan.lead, serde_json::to_string(&p.plan.reviewers)?],
        )?;
        Ok(())
    }

    /// Les sessions proposées dans ce salon, dans l'ordre.
    pub fn proposals(&self, room: &str) -> Result<Vec<Proposal>> {
        select(&self.conn.lock().unwrap(), "room=?1 ORDER BY rowid", room)
    }

    pub fn proposal(&self, id: &str) -> Result<Proposal> {
        select(&self.conn.lock().unwrap(), "id=?1", id)?.pop().ok_or_else(|| anyhow!("proposition introuvable"))
    }

    /// Oublie les propositions sans réponse dont le fil du salon ne parle plus.
    pub fn prune_proposals(&self, room: &str) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "DELETE FROM proposals WHERE room=?1 AND state='open'
             AND NOT EXISTS(SELECT 1 FROM messages WHERE session_id=?1 AND instr(body, proposals.id))",
            [room],
        )?;
        Ok(())
    }

    /// La proposition dont vient cette session.
    pub fn proposal_of(&self, session: &str) -> Result<Option<Proposal>> {
        Ok(select(&self.conn.lock().unwrap(), "session=?1", session)?.pop())
    }

    /// L'utilisateur choisit. Faux s'il l'a déjà fait, ailleurs ou d'un double clic.
    pub fn choose_proposal(&self, id: &str, choice: Choice, plan: &Plan) -> Result<bool> {
        let changed = self.conn.lock().unwrap().execute(
            "UPDATE proposals SET state=?2, title=?3, task=?4, lead=?5, reviewers=?6 WHERE id=?1 AND state='open'",
            params![id, word(choice), plan.title, plan.task, plan.lead, serde_json::to_string(&plan.reviewers)?],
        )?;
        Ok(changed == 1)
    }

    /// La session lancée ; sans session, le lancement a échoué et le choix est à refaire.
    pub fn set_proposal_session(&self, id: &str, session: Option<&str>) -> Result<()> {
        let state = word(if session.is_some() { Choice::Launched } else { Choice::Open });
        self.conn.lock().unwrap().execute("UPDATE proposals SET session=?2, state=?3 WHERE id=?1", params![id, session, state])?;
        Ok(())
    }

    /// La session a fini. `report` : ce qu'il faut en dire dans le salon, s'il y a du nouveau.
    pub fn end_proposal(&self, id: &str, outcome: Outcome, files: Option<u32>, report: Option<&str>) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "UPDATE proposals SET outcome=?2, files=?3, report=coalesce(?4, report) WHERE id=?1",
            params![id, word(outcome), files, report],
        )?;
        Ok(())
    }

    /// Les nouvelles qui attendent dans ce salon : la proposition, et le texte.
    pub fn waiting_reports(&self, room: &str) -> Result<Vec<(String, String)>> {
        let c = self.conn.lock().unwrap();
        let mut st = c.prepare("SELECT id, report FROM proposals WHERE room=?1 AND report IS NOT NULL ORDER BY rowid")?;
        let rows = st.query_map([room], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Ces nouvelles entrent dans le fil du salon.
    pub fn record_report(&self, room: &str, proposal: &str, text: &str) -> Result<()> {
        let message = Message { report: Some(proposal.into()), ..Message::user(text.into()) };
        self.add_message(room, None, &message)?;
        self.conn.lock().unwrap().execute("UPDATE proposals SET report=NULL WHERE id=?1 AND report=?2", [proposal, text])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_has_one_room_and_its_proposals_are_chosen_once() {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap().id;
        assert!(store.room(&project).unwrap().is_none());
        let room = store.create_room(&project).unwrap();
        assert!(room.room && room.title == "Salon");
        assert!(store.create_room(&project).is_err(), "un seul salon par projet");
        let session = store.create_session(&project).unwrap();
        assert!(!store.session(&session.id).unwrap().room);
        assert_eq!(store.room(&project).unwrap().unwrap().id, room.id);

        let plan = Plan { title: "CSV".into(), task: "Écris".into(), lead: "leza".into(), reviewers: vec!["zabrico".into()] };
        let proposal = Proposal {
            id: "p".into(),
            room: room.id.clone(),
            bot: "pelikan".into(),
            plan: plan.clone(),
            state: Choice::Open,
            session: None,
            outcome: None,
            files: None,
        };
        store.add_proposal(&proposal).unwrap();
        assert_eq!(store.proposals(&room.id).unwrap(), [proposal]);
        let edited = Plan { title: "CSV par morceaux".into(), ..plan };
        assert!(store.choose_proposal("p", Choice::Launched, &edited).unwrap());
        assert!(!store.choose_proposal("p", Choice::Ignored, &edited).unwrap(), "déjà choisi");
        // Le lancement échoue : le choix est à refaire, la retouche reste.
        store.set_proposal_session("p", None).unwrap();
        assert!(store.choose_proposal("p", Choice::Launched, &edited).unwrap());
        store.set_proposal_session("p", Some(&session.id)).unwrap();
        assert_eq!(store.proposal_of(&session.id).unwrap().unwrap().plan, edited);
        assert_eq!(store.session(&session.id).unwrap().asked_in, Some(room.id.clone()));

        store.end_proposal("p", Outcome::Done, Some(2), Some("fini")).unwrap();
        store.end_proposal("p", Outcome::Done, Some(3), None).unwrap();
        assert_eq!(store.waiting_reports(&room.id).unwrap(), [("p".to_string(), "fini".to_string())]);
        store.record_report(&room.id, "p", "fini").unwrap();
        assert!(store.waiting_reports(&room.id).unwrap().is_empty());
        // Ces nouvelles ne sont pas un message de l'utilisateur : rien à rejouer.
        assert!(store.last_user_id(&room.id).unwrap().is_none());
        assert!(store.user_message(&room.id, 0, "fini").unwrap().is_none());

        // La session supprimée, la proposition reste ; le salon supprimé, elle part avec lui.
        store.delete_session(&session.id).unwrap();
        let left = store.proposal("p").unwrap();
        assert_eq!((left.state, left.session, left.outcome, left.files), (Choice::Launched, None, Some(Outcome::Done), Some(3)));
        store.delete_session(&room.id).unwrap();
        assert!(store.proposal("p").is_err() && store.room(&project).unwrap().is_none());
        std::fs::remove_dir_all(&dir).ok();
    }
}
