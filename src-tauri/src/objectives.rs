//! Les objectifs de l'Assistant : des conversations qu'il mène seul, dans la durée. Chacun a son
//! but, son état, son journal de bord, son budget de temps par jour et son prochain réveil, que
//! l'agent programme lui-même (`schedule_wake`). L'app le relance à l'heure dite tant qu'elle
//! tourne (fermer la fenêtre la cache alors sans la quitter) ; les réveils manqués pendant
//! qu'elle était fermée passent à son lancement suivant.
//!
//! Gardés dans `<données de l'app>/assistant/objectifs.json`.

use crate::clock::now_secs;
use crate::json_file::{self, Read};
use crate::state::AppState;
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use time::{OffsetDateTime, PrimitiveDateTime, UtcOffset};

/// Budget de travail autonome par jour, par défaut, en minutes.
pub const DEFAULT_BUDGET_MINUTES: u32 = 60;
/// Lignes du journal de bord gardées (les plus anciennes partent).
const LOG_KEEP: usize = 500;
/// Lignes du journal données au modèle à chaque tour.
const LOG_IN_PROMPT: usize = 12;
/// Fréquence à laquelle l'app regarde si un réveil est dû.
const TICK: Duration = Duration::from_secs(20);
/// Un réveil unique qui n'a pas pu partir (aucun modèle choisi, par exemple) est retenté après ce temps.
const RETRY_SECS: u64 = 3600;
/// Longueur au plus du titre d'un objectif, tiré de son but.
const TITLE_MAX: usize = 60;
/// Qui parle quand un réveil lance un tour (affiché dans le fil).
pub const WAKE_ORIGIN: &str = "réveil";

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Active,
    Paused,
    Done,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    Hourly,
    Daily,
    Weekly,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Wake {
    /// Secondes depuis 1970.
    pub at: u64,
    /// Ce que l'agent veut faire à ce réveil.
    pub note: String,
    #[serde(default)]
    pub repeat: Option<Repeat>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct LogEntry {
    pub t: u64,
    pub text: String,
    /// `agent` (écrit par lui), `reveil`, `systeme` (budget, arrêt…), `fin`.
    pub kind: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Objective {
    /// La conversation de l'Assistant qui le porte.
    pub session_id: String,
    pub goal: String,
    pub state: State,
    pub created: u64,
    #[serde(default)]
    pub wake: Option<Wake>,
    pub budget_minutes: u32,
    /// Jour (AAAA-MM-JJ, heure locale) et secondes de travail autonome ce jour-là.
    #[serde(default)]
    pub used_day: String,
    #[serde(default)]
    pub used_secs: u64,
    /// Dernière visite de l'utilisateur : le journal écrit depuis est « nouveau ».
    #[serde(default)]
    pub seen: u64,
    #[serde(default)]
    pub log: Vec<LogEntry>,
}

impl Objective {
    /// Secondes de travail autonome encore permises aujourd'hui.
    pub fn remaining_today(&self, today: &str) -> u64 {
        let used = if self.used_day == today { self.used_secs } else { 0 };
        (self.budget_minutes as u64 * 60).saturating_sub(used)
    }

    fn note(&mut self, kind: &str, text: impl Into<String>) {
        self.log.push(LogEntry { t: now_secs(), text: text.into(), kind: kind.into() });
        if self.log.len() > LOG_KEEP {
            self.log.drain(..self.log.len() - LOG_KEEP);
        }
    }
}

/// Les objectifs, en mémoire et sur disque.
#[derive(Default)]
pub struct Objectives {
    inner: Mutex<Option<Vec<Objective>>>,
}

fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("assistant").join("objectifs.json")
}

impl Objectives {
    /// Lit, modifie et enregistre la liste. Lue sur disque la première fois.
    pub fn with<R>(&self, data_dir: &Path, f: impl FnOnce(&mut Vec<Objective>) -> R) -> R {
        let mut inner = self.inner.lock().unwrap();
        let list = inner.get_or_insert_with(|| match json_file::read(&path(data_dir)) {
            Read::Found(list) => list,
            Read::Missing | Read::Broken => vec![],
        });
        let before = list.clone();
        let out = f(list);
        if *list != before
            && let Err(e) = json_file::write(&path(data_dir), list)
        {
            eprintln!("{e:#}");
        }
        out
    }

    pub fn list(&self, data_dir: &Path) -> Vec<Objective> {
        self.with(data_dir, |l| l.clone())
    }

    pub fn get(&self, data_dir: &Path, session_id: &str) -> Option<Objective> {
        self.with(data_dir, |l| l.iter().find(|o| o.session_id == session_id).cloned())
    }

    /// Change l'objectif de cette conversation ; erreur s'il n'y en a pas.
    pub fn update<R>(&self, data_dir: &Path, session_id: &str, f: impl FnOnce(&mut Objective) -> R) -> Result<R> {
        self.with(data_dir, |l| l.iter_mut().find(|o| o.session_id == session_id).map(f))
            .ok_or_else(|| anyhow!("cette conversation n'est pas un objectif"))
    }

    /// Un réveil attend : fermer la fenêtre doit laisser l'app tourner.
    pub fn has_wakes(&self, data_dir: &Path) -> bool {
        self.with(data_dir, |l| l.iter().any(|o| o.state == State::Active && o.wake.is_some()))
    }
}

/// Heure locale de maintenant, ou UTC si le fuseau est introuvable.
fn local_now() -> OffsetDateTime {
    OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc())
}

/// Décalage de l'heure locale sur UTC à ce moment-là : il change avec l'heure d'été.
fn local_offset(at: OffsetDateTime) -> UtcOffset {
    UtcOffset::local_offset_at(at).unwrap_or(UtcOffset::UTC)
}

/// Le moment où les horloges affichent `clock`, selon le décalage en vigueur ce jour-là.
fn local(clock: PrimitiveDateTime, offset: impl Fn(OffsetDateTime) -> UtcOffset) -> OffsetDateTime {
    let near = clock.assume_offset(offset(clock.assume_utc()));
    clock.assume_offset(offset(near))
}

/// Moment d'un réveil : `in_minutes`, ou `at` en heure locale, « HH:MM » (la prochaine fois que
/// cette heure arrive) ou « AAAA-MM-JJ HH:MM ».
pub fn wake_time(args: &Value, now: OffsetDateTime, offset: impl Fn(OffsetDateTime) -> UtcOffset) -> Result<u64> {
    let now_secs = now.unix_timestamp().max(0) as u64;
    if let Some(m) = args["in_minutes"].as_u64() {
        if m == 0 {
            bail!("in_minutes doit valoir au moins 1");
        }
        return Ok(now_secs + m * 60);
    }
    let at = args["at"].as_str().map(str::trim).ok_or_else(|| anyhow!("donne in_minutes, ou at (« HH:MM » ou « AAAA-MM-JJ HH:MM »)"))?;
    let hm = |s: &str| -> Result<time::Time> {
        let (h, m) = s.split_once(':').ok_or_else(|| anyhow!("heure invalide : {s}"))?;
        time::Time::from_hms(h.parse()?, m.parse()?, 0).map_err(|_| anyhow!("heure invalide : {s}"))
    };
    let when = match at.split_once(' ') {
        Some((day, clock)) => {
            let format = time::macros::format_description!("[year]-[month]-[day]");
            let date = time::Date::parse(day, &format).map_err(|_| anyhow!("date invalide : {day}"))?;
            local(PrimitiveDateTime::new(date, hm(clock)?), offset)
        }
        None => {
            let clock = PrimitiveDateTime::new(now.date(), hm(at)?);
            let today = local(clock, &offset);
            if today > now { today } else { local(clock + time::Duration::days(1), &offset) }
        }
    };
    if when <= now {
        bail!("ce moment est déjà passé : {at}");
    }
    Ok(when.unix_timestamp() as u64)
}

/// Prochain réveil après `now` d'un réveil qui se répète ; aucun sinon.
fn next(wake: &Wake, now: u64, offset: impl Fn(OffsetDateTime) -> UtcOffset) -> Option<Wake> {
    let at = match wake.repeat? {
        Repeat::Hourly => wake.at + 3600 * ((now + 3600).saturating_sub(wake.at) / 3600),
        Repeat::Daily => same_hour(wake.at, now, 1, offset),
        Repeat::Weekly => same_hour(wake.at, now, 7, offset),
    };
    Some(Wake { at, ..wake.clone() })
}

/// La prochaine fois après `now` que les horloges affichent l'heure de `at`, de `days` en `days` jours :
/// « tous les matins à 8 h » reste à 8 h quand l'heure change.
fn same_hour(at: u64, now: u64, days: i64, offset: impl Fn(OffsetDateTime) -> UtcOffset) -> u64 {
    let Ok(utc) = OffsetDateTime::from_unix_timestamp(at as i64) else { return now + days as u64 * 86_400 };
    let there = utc.to_offset(offset(utc));
    let mut clock = PrimitiveDateTime::new(there.date(), there.time());
    loop {
        let when = local(clock, &offset).unix_timestamp() as u64;
        if when > now {
            return when;
        }
        clock += time::Duration::days(days);
    }
}

/// Outils d'une conversation qui porte un objectif.
pub fn specs() -> Vec<Value> {
    use crate::tools::spec;
    vec![
        spec(
            "schedule_wake",
            "Schedule your next run on this objective: the app will start you again then, with your note. One wake at a time: a new one replaces the previous. Use repeat for regular work (every morning: at \"08:00\" with repeat \"daily\").",
            json!({"type": "object", "properties": {
                "in_minutes": {"type": "integer", "description": "Wake in this many minutes"},
                "at": {"type": "string", "description": "Or at this local time: \"HH:MM\" (next time it comes) or \"YYYY-MM-DD HH:MM\""},
                "repeat": {"type": "string", "enum": ["hourly", "daily", "weekly"], "description": "Wake again at this rhythm"},
                "note": {"type": "string", "description": "What you will do then"}
            }, "required": ["note"]}),
        ),
        spec(
            "objective_log",
            "Write a line in this objective's logbook: what you did, found or decided. The user reads it to follow your work; you read it at each run.",
            json!({"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}),
        ),
        spec(
            "objective_done",
            "Mark this objective as done (no more wakes), with a summary for the user.",
            json!({"type": "object", "properties": {"summary": {"type": "string"}}, "required": ["summary"]}),
        ),
    ]
}

/// Exécute un outil d'objectif. `None` : ce n'est pas un outil d'objectif.
pub fn execute(state: &AppState, session_id: &str, name: &str, args: &Value) -> Option<Result<String>> {
    let dir = &state.data_dir;
    let text = |k: &str| args[k].as_str().map(str::trim).filter(|t| !t.is_empty()).ok_or_else(|| anyhow!("argument manquant : {k}"));
    let result = match name {
        "schedule_wake" => (|| {
            let note = text("note")?.to_string();
            let at = wake_time(args, local_now(), local_offset)?;
            let repeat = match args["repeat"].as_str() {
                None | Some("") => None,
                Some(r) => Some(serde_json::from_value::<Repeat>(json!(r)).map_err(|_| anyhow!("repeat inconnu : {r}"))?),
            };
            let when = describe(at);
            state.objectives.update(dir, session_id, |o| {
                o.wake = Some(Wake { at, note: note.clone(), repeat });
                if o.state == State::Done {
                    o.state = State::Active;
                }
            })?;
            Ok(format!("Réveil programmé {when}{} : {note}", repeat.map(|r| format!(" (puis {})", rhythm(r))).unwrap_or_default()))
        })(),
        "objective_log" => (|| {
            let t = text("text")?.to_string();
            state.objectives.update(dir, session_id, |o| o.note("agent", t))?;
            Ok("Noté dans le journal de bord.".into())
        })(),
        "objective_done" => (|| {
            let summary = text("summary")?.to_string();
            state.objectives.update(dir, session_id, |o| {
                o.state = State::Done;
                o.wake = None;
                o.note("fin", summary);
            })?;
            Ok("Objectif terminé : plus de réveil.".into())
        })(),
        _ => return None,
    };
    state.signal("objectives", "");
    Some(result)
}

fn rhythm(r: Repeat) -> &'static str {
    match r {
        Repeat::Hourly => "toutes les heures",
        Repeat::Daily => "chaque jour",
        Repeat::Weekly => "chaque semaine",
    }
}

/// « le 2026-12-16 à 08:00 », en heure locale.
fn describe(at: u64) -> String {
    match OffsetDateTime::from_unix_timestamp(at as i64) {
        Ok(t) => {
            let t = t.to_offset(local_offset(t));
            format!("le {:04}-{:02}-{:02} à {:02}:{:02}", t.year(), u8::from(t.month()), t.day(), t.hour(), t.minute())
        }
        Err(_) => "plus tard".into(),
    }
}

/// Ce que le modèle sait de l'objectif de sa conversation, en tête de son prompt.
pub fn prompt_section(o: &Objective) -> String {
    let wake = match &o.wake {
        Some(w) => format!("Next wake: {} ({}).", describe(w.at), w.note),
        None => "No wake scheduled.".into(),
    };
    let log: Vec<String> =
        o.log.iter().rev().take(LOG_IN_PROMPT).rev().map(|e| format!("- {} [{}] {}", describe(e.t), e.kind, e.text)).collect();
    let log = if log.is_empty() { "(empty)".to_string() } else { log.join("\n") };
    format!(
        "\n## Your objective\n\n\
         This conversation carries a long-running objective that you pursue on your own, over time:\n\n{goal}\n\n\
         State: {state:?}. {wake} Autonomous work budget: {budget} minutes per day.\n\n\
         Logbook (latest):\n{log}\n\n\
         How to work on it:\n\
         - Each run (when the user writes, or when a wake starts you): read the logbook, do one useful step, \
         write what you did with objective_log, then schedule your next run with schedule_wake, or call \
         objective_done when the goal is reached.\n\
         - Keep notes and results in your computer (a folder per objective under ~/objectifs) and in ~/memoire.\n\
         - Never act in the user's name on your own: no message sent, nothing published, bought, signed up for or \
         deleted outside your computer. Prepare it, write it in the logbook, and ask the user.\n",
        goal = o.goal.trim(),
        state = o.state,
        budget = o.budget_minutes,
    )
}

/// Le texte qui relance l'agent à un réveil. L'heure y est : un réveil avancé (« Réveiller »)
/// ou en retard ne doit pas lui faire croire que son horloge se trompe.
fn wake_text(w: &Wake, late: bool) -> String {
    let late = if late { " (en retard : l'app était fermée à l'heure prévue)" } else { "" };
    format!(
        "Réveil programmé{late} : {}. Nous sommes {}. Continue l'objectif. Personne ne regarde : ne pose pas \
         de question, note-la dans le journal de bord et avance sur le reste.",
        w.note.trim().trim_end_matches('.'),
        describe(now_secs()),
    )
}

/// Les réveils dus : chaque objectif actif dont l'heure est passée, que rien n'occupe, est relancé.
/// `late_before` : un réveil prévu avant ce moment a été manqué (app fermée).
pub fn tick(state: &Arc<AppState>, late_before: u64) {
    let now = now_secs();
    let today = crate::clock::today();
    // (conversation, réveil, secondes de budget restantes)
    let due: Vec<(String, Wake, u64)> = state.objectives.with(&state.data_dir, |list| {
        let mut due = Vec::new();
        for o in list.iter_mut().filter(|o| o.state == State::Active) {
            let Some(wake) = o.wake.clone().filter(|w| w.at <= now) else { continue };
            if state.is_running(&o.session_id) {
                continue;
            }
            let remaining = o.remaining_today(&today);
            if remaining == 0 {
                // Rien de plus aujourd'hui : le réveil passe au lendemain, même heure.
                let at = same_hour(wake.at, now, 1, local_offset);
                o.note("systeme", format!("Budget du jour atteint : réveil reporté {}.", describe(at)));
                o.wake = Some(Wake { at, ..wake });
                continue;
            }
            o.wake = next(&wake, now, local_offset);
            o.note("reveil", wake.note.clone());
            due.push((o.session_id.clone(), wake, remaining));
        }
        due
    });
    for (session_id, wake, remaining) in due {
        if let Err(e) = start_wake(state, &session_id, &wake_text(&wake, wake.at < late_before), Some(remaining)) {
            let missed = state.objectives.update(&state.data_dir, &session_id, |o| {
                // Sans répétition, il n'y aurait plus rien pour relancer l'objectif.
                let retry = o.wake.get_or_insert(Wake { at: now + RETRY_SECS, ..wake });
                let when = describe(retry.at);
                o.note("systeme", format!("Réveil impossible : {e:#}. Prochain essai {when}."));
            });
            missed.ok();
        }
        state.signal("objectives", "");
    }
}

/// Crée un objectif : une conversation de l'Assistant, dont le premier message est le but.
pub fn create(state: &Arc<AppState>, goal: &str, budget_minutes: Option<u32>) -> Result<crate::types::Session> {
    let goal = goal.trim();
    if goal.is_empty() {
        bail!("Dis ce que Willy doit poursuivre.");
    }
    let session = state.store.create_session(&state.assistant_project()?.id)?;
    let first_line = goal.lines().next().unwrap_or_default();
    let title: String = first_line.chars().take(TITLE_MAX).collect();
    let title = if title.len() < first_line.len() { format!("{}…", title.trim_end()) } else { title };
    state.store.rename_session(&session.id, &title)?;
    let now = now_secs();
    state.objectives.with(&state.data_dir, |l| {
        l.push(Objective {
            session_id: session.id.clone(),
            goal: goal.to_string(),
            state: State::Active,
            created: now,
            wake: None,
            budget_minutes: budget_minutes.unwrap_or(DEFAULT_BUDGET_MINUTES).max(1),
            used_day: String::new(),
            used_secs: 0,
            seen: now,
            log: vec![],
        })
    });
    state.signal("objectives", "");
    crate::runner::send(state, &session.id, format!("Nouvel objectif : {goal}").into())?;
    state.store.session(&session.id)
}

/// Pause (plus de réveil), reprise, ou fini.
pub fn set_state(state: &AppState, session_id: &str, value: State) -> Result<()> {
    state.objectives.update(&state.data_dir, session_id, |o| {
        o.state = value;
        if value == State::Done {
            o.wake = None;
        }
    })?;
    state.signal("objectives", "");
    Ok(())
}

/// L'utilisateur a vu l'objectif : son journal est lu jusqu'ici.
pub fn seen(state: &AppState, session_id: &str) {
    if state.objectives.update(&state.data_dir, session_id, |o| o.seen = now_secs()).is_ok() {
        state.signal("objectives", "");
    }
}

/// Réveil demandé par l'utilisateur (« Réveiller ») : un tour tout de suite, hors budget, sans
/// toucher au réveil prévu.
pub fn wake_now(state: &Arc<AppState>, session_id: &str) -> Result<()> {
    if state.objectives.get(&state.data_dir, session_id).is_none() {
        bail!("cette conversation n'est pas un objectif");
    }
    let wake = Wake { at: now_secs(), note: "réveil demandé par l'utilisateur".into(), repeat: None };
    start_wake(state, session_id, &wake_text(&wake, false), None)?;
    state.objectives.update(&state.data_dir, session_id, |o| o.note("reveil", wake.note))?;
    state.signal("objectives", "");
    Ok(())
}

/// Lance le tour d'un réveil, arrêté au bout de `limit` secondes (ce qui reste du budget du
/// jour) ; son temps est compté dans le budget. Sans limite, il est hors budget.
fn start_wake(state: &Arc<AppState>, session_id: &str, text: &str, limit: Option<u64>) -> Result<()> {
    let ctx = crate::runner::start(state, session_id)?;
    let cancel = ctx.cancel.clone();
    let (st, sid, text) = (state.clone(), session_id.to_string(), text.to_string());
    crate::runner::spawn(ctx, move |ctx| async move {
        let started = std::time::Instant::now();
        let watchdog = limit.map(|secs| {
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(secs)).await;
                cancel.cancel();
            })
        });
        let cue = crate::rounds::Cue::Message { draft: text.into(), origin: Some(WAKE_ORIGIN.into()) };
        crate::agent::run_turn_as(ctx, cue).await;
        if let Some(w) = watchdog {
            w.abort();
        }
        let Some(limit) = limit else { return };
        let spent = started.elapsed().as_secs();
        st.objectives
            .update(&st.data_dir, &sid, |o| {
                let day = crate::clock::today();
                if o.used_day != day {
                    o.used_day = day;
                    o.used_secs = 0;
                }
                o.used_secs += spent;
                if spent >= limit {
                    o.note("systeme", "Budget du jour atteint : tour arrêté.");
                }
            })
            .ok();
        st.signal("objectives", "");
    });
    Ok(())
}

/// Regarde les réveils tant que l'app tourne. Ceux passés pendant qu'elle était fermée partent
/// au premier passage, notés en retard.
pub async fn run(state: Arc<AppState>) {
    let started = now_secs();
    loop {
        tick(&state, started);
        tokio::time::sleep(TICK).await;
    }
}

/// Arrêt d'urgence : tous les objectifs en pause (plus de réveil), les tours de l'Assistant
/// arrêtés, la machine en pause.
pub async fn stop_all(state: &Arc<AppState>) -> Result<()> {
    let sessions = state.objectives.with(&state.data_dir, |list| {
        for o in list.iter_mut().filter(|o| o.state == State::Active) {
            o.state = State::Paused;
            o.note("systeme", "Arrêt d'urgence : objectif mis en pause.");
        }
        list.iter().map(|o| o.session_id.clone()).collect::<Vec<_>>()
    });
    let chats = state.store.sessions(crate::store::ASSISTANT_PROJECT).map(|l| l.into_iter().map(|s| s.id)).into_iter().flatten();
    for id in sessions.into_iter().chain(chats) {
        crate::runner::halt(state, &id);
    }
    if state.machine.status(&state.data_dir).state == "running" {
        crate::machine::Machine::pause(state).await?;
    }
    state.signal("objectives", "");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn wake_times_are_read_in_local_time() {
        let now = datetime!(2026-12-15 14:30 +01:00);
        let at = |a: Value| {
            wake_time(&a, now, |_| now.offset()).map(|t| OffsetDateTime::from_unix_timestamp(t as i64).unwrap().to_offset(now.offset()))
        };
        assert_eq!(at(json!({"in_minutes": 90})).unwrap(), datetime!(2026-12-15 16:00 +01:00));
        assert_eq!(at(json!({"at": "18:00"})).unwrap(), datetime!(2026-12-15 18:00 +01:00));
        // Déjà passée aujourd'hui : demain.
        assert_eq!(at(json!({"at": "08:00"})).unwrap(), datetime!(2026-12-16 08:00 +01:00));
        assert_eq!(at(json!({"at": "2026-12-20 09:15"})).unwrap(), datetime!(2026-12-20 09:15 +01:00));
        for bad in [json!({}), json!({"in_minutes": 0}), json!({"at": "25:00"}), json!({"at": "2026-12-01 09:00"}), json!({"at": "demain"})]
        {
            assert!(at(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_repeated_wake_moves_past_now() {
        let w = Wake { at: 1000, note: "x".into(), repeat: Some(Repeat::Hourly) };
        let utc = |_| UtcOffset::UTC;
        assert_eq!(next(&w, 1000, utc).unwrap().at, 4600);
        assert_eq!(next(&w, 9000, utc).unwrap().at, 11_800);
        assert_eq!(next(&Wake { repeat: None, ..w }, 9000, utc), None);
    }

    #[test]
    fn a_daily_wake_keeps_its_hour_when_the_clocks_change() {
        // Paris en 2027 : heure d'été du 28 mars, 1 h UTC, au 31 octobre, 1 h UTC.
        let paris = |t: OffsetDateTime| {
            let summer = t >= datetime!(2027-03-28 1:00 UTC) && t < datetime!(2027-10-31 1:00 UTC);
            UtcOffset::from_hms(if summer { 2 } else { 1 }, 0, 0).unwrap()
        };
        let after = |at: OffsetDateTime, repeat| {
            let wake = Wake { at: at.unix_timestamp() as u64, note: "x".into(), repeat: Some(repeat) };
            OffsetDateTime::from_unix_timestamp(next(&wake, wake.at, paris).unwrap().at as i64).unwrap()
        };
        assert_eq!(after(datetime!(2027-03-27 8:00 +1), Repeat::Daily), datetime!(2027-03-28 8:00 +2));
        assert_eq!(after(datetime!(2027-10-30 8:00 +2), Repeat::Daily), datetime!(2027-10-31 8:00 +1));
        assert_eq!(after(datetime!(2027-03-25 8:00 +1), Repeat::Weekly), datetime!(2027-04-01 8:00 +2));
        // « 08:00 », demandé la veille du changement.
        let now = datetime!(2027-03-27 20:00 +1);
        assert_eq!(wake_time(&json!({"at": "08:00"}), now, paris).unwrap(), datetime!(2027-03-28 8:00 +2).unix_timestamp() as u64);
    }

    #[test]
    fn the_budget_is_counted_per_day() {
        let mut o = Objective {
            session_id: "s".into(),
            goal: "g".into(),
            state: State::Active,
            created: 0,
            wake: None,
            budget_minutes: 10,
            used_day: "2026-12-15".into(),
            used_secs: 540,
            seen: 0,
            log: vec![],
        };
        assert_eq!(o.remaining_today("2026-12-15"), 60);
        assert_eq!(o.remaining_today("2026-12-16"), 600);
        o.used_secs = 900;
        assert_eq!(o.remaining_today("2026-12-15"), 0);
        for i in 0..LOG_KEEP + 3 {
            o.note("agent", format!("{i}"));
        }
        assert_eq!((o.log.len(), o.log[0].text.as_str()), (LOG_KEEP, "3"));
    }

    #[test]
    fn objectives_are_kept_on_disk() {
        let dir = crate::testing::temp_dir();
        let o = Objective {
            session_id: "s1".into(),
            goal: "surveiller".into(),
            state: State::Active,
            created: 1,
            wake: Some(Wake { at: 5, note: "n".into(), repeat: Some(Repeat::Daily) }),
            budget_minutes: 30,
            used_day: String::new(),
            used_secs: 0,
            seen: 0,
            log: vec![],
        };
        Objectives::default().with(&dir, |l| l.push(o.clone()));
        let again = Objectives::default();
        assert_eq!(again.list(&dir), vec![o]);
        assert!(again.has_wakes(&dir));
        assert!(again.update(&dir, "inconnue", |_| ()).is_err());
        again.update(&dir, "s1", |o| o.state = State::Paused).unwrap();
        assert!(!Objectives::default().has_wakes(&dir));
        std::fs::remove_dir_all(&dir).ok();
    }
}
