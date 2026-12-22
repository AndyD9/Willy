//! Suivi des CLI en route dans un terminal (`Runs`) : sortie rejouée au retour sur la session, statut
//! pour la barre latérale.

use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

// ---------- statut ----------

/// Ce que fait le CLI, deviné d'après sa sortie.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// De la sortie dans les dernières secondes.
    Working,
    /// Plus de sortie, ou il a sonné : il attend l'utilisateur.
    Waiting,
    Exited,
}

/// Silence après lequel un CLI qui écrivait est considéré comme en attente.
const QUIET: Duration = Duration::from_secs(3);
/// Une sortie qui suit une frappe d'aussi près est son écho, pas du travail.
const ECHO: Duration = Duration::from_millis(200);

/// Où en est la lecture d'une séquence d'échappement : un BEL qui termine une séquence OSC
/// (titre de fenêtre…) n'est pas une sonnerie.
#[derive(Clone, Copy, PartialEq)]
enum Parse {
    Text,
    Escape,
    Osc,
    OscEscape,
}

/// Suit le statut d'un CLI d'après ce qu'il écrit et ce qu'on lui tape. Heuristique : un CLI qui
/// anime son écran en attendant reste « working ».
pub struct Tracker {
    status: Status,
    last_output: Instant,
    last_input: Option<Instant>,
    parse: Parse,
}

impl Tracker {
    pub fn new(now: Instant) -> Self {
        Tracker { status: Status::Working, last_output: now, last_input: None, parse: Parse::Text }
    }

    pub fn status(&self) -> Status {
        self.status
    }

    fn set(&mut self, status: Status) -> Option<Status> {
        (self.status != status).then(|| {
            self.status = status;
            status
        })
    }

    /// L'utilisateur a tapé quelque chose.
    pub fn input(&mut self, now: Instant) {
        self.last_input = Some(now);
    }

    /// Le CLI a écrit. Renvoie le nouveau statut s'il a changé.
    pub fn output(&mut self, bytes: &[u8], now: Instant) -> Option<Status> {
        let mut bell = false;
        for &b in bytes {
            self.parse = match (self.parse, b) {
                (Parse::Text, 0x07) => {
                    bell = true;
                    Parse::Text
                }
                (Parse::Text, 0x1b) => Parse::Escape,
                (Parse::Escape, b']') => Parse::Osc,
                (Parse::Escape, _) => Parse::Text,
                (Parse::Osc, 0x07) => Parse::Text,
                (Parse::Osc, 0x1b) => Parse::OscEscape,
                (Parse::OscEscape, b'\\') => Parse::Text,
                (Parse::OscEscape, _) => Parse::Osc,
                (state, _) => state,
            };
        }
        if bell {
            return self.set(Status::Waiting);
        }
        if self.last_input.is_some_and(|t| now.duration_since(t) < ECHO) {
            return None;
        }
        self.last_output = now;
        self.set(Status::Working)
    }

    /// Le temps passe : un CLI qui n'écrit plus attend.
    pub fn tick(&mut self, now: Instant) -> Option<Status> {
        if self.status == Status::Working && now.duration_since(self.last_output) >= QUIET {
            return self.set(Status::Waiting);
        }
        None
    }
}

// ---------- CLI en route ----------

/// Derniers octets de sortie gardés par CLI, rejoués quand l'interface revient sur la session.
const REPLAY_BYTES: usize = 200 * 1024;

struct Run {
    term_id: String,
    replay: VecDeque<u8>,
    tracker: Tracker,
}

/// Ce que l'interface reçoit en revenant sur une session dont le CLI tourne.
pub struct Attached {
    pub term_id: String,
    pub replay: Vec<u8>,
    pub status: Status,
}

/// Les CLI en route, un par session. Le terminal d'un agent est lié à sa session, pas à
/// l'écran : il continue quand on change de session, et s'arrête avec elle.
#[derive(Default)]
pub struct Runs {
    map: Mutex<HashMap<String, Run>>,
}

impl Runs {
    /// Enregistre le CLI de la session avant de le lancer, pour ne rien perdre de sa sortie.
    /// Renvoie le terminal qu'il remplace, à fermer.
    pub fn start(&self, session_id: &str, term_id: &str) -> Option<String> {
        let run = Run { term_id: term_id.into(), replay: VecDeque::new(), tracker: Tracker::new(Instant::now()) };
        self.map.lock().unwrap().insert(session_id.into(), run).map(|old| old.term_id)
    }

    pub fn attach(&self, session_id: &str) -> Option<Attached> {
        let map = self.map.lock().unwrap();
        let run = map.get(session_id)?;
        Some(Attached {
            term_id: run.term_id.clone(),
            replay: run.replay.iter().copied().collect(),
            status: run.tracker.status(),
        })
    }

    /// Sortie du terminal `term_id` de la session. Renvoie le nouveau statut s'il a changé.
    pub fn output(&self, session_id: &str, term_id: &str, bytes: &[u8]) -> Option<Status> {
        let mut map = self.map.lock().unwrap();
        let run = map.get_mut(session_id).filter(|r| r.term_id == term_id)?;
        run.replay.extend(bytes);
        let extra = run.replay.len().saturating_sub(REPLAY_BYTES);
        run.replay.drain(..extra);
        run.tracker.output(bytes, Instant::now())
    }

    /// L'utilisateur a tapé dans le terminal `term_id` (s'il est celui d'un agent).
    pub fn input(&self, term_id: &str) {
        if let Some(run) = self.map.lock().unwrap().values_mut().find(|r| r.term_id == term_id) {
            run.tracker.input(Instant::now());
        }
    }

    /// Statuts qui ont changé avec le temps : (session, statut).
    pub fn tick(&self) -> Vec<(String, Status)> {
        let now = Instant::now();
        let mut map = self.map.lock().unwrap();
        map.iter_mut().filter_map(|(id, run)| run.tracker.tick(now).map(|s| (id.clone(), s))).collect()
    }

    /// Le terminal `term_id` s'est terminé. Renvoie true si c'était bien le CLI de la session
    /// (et pas un ancien, remplacé depuis).
    pub fn exited(&self, session_id: &str, term_id: &str) -> bool {
        let mut map = self.map.lock().unwrap();
        if map.get(session_id).is_some_and(|r| r.term_id == term_id) {
            map.remove(session_id);
            return true;
        }
        false
    }

    /// Le CLI de la session tourne-t-il dans un terminal ?
    pub fn has(&self, session_id: &str) -> bool {
        self.map.lock().unwrap().contains_key(session_id)
    }

    /// Oublie le CLI de la session (supprimée, ou reprise dans le fil). Renvoie son terminal, à fermer.
    pub fn remove(&self, session_id: &str) -> Option<String> {
        self.map.lock().unwrap().remove(session_id).map(|r| r.term_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(windows))]
    use crate::testing::temp_dir;

    #[test]
    fn status_follows_output_silence_and_bell() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut t = Tracker::new(t0);
        assert_eq!(t.status(), Status::Working, "au lancement, il travaille");
        assert_eq!(t.output(b"bonjour", at(100)), None);
        assert_eq!(t.tick(at(2000)), None, "moins de 3 s de silence");
        assert_eq!(t.tick(at(3100)), Some(Status::Waiting));
        assert_eq!(t.tick(at(9000)), None, "déjà en attente");
        assert_eq!(t.output(b"je reprends", at(9100)), Some(Status::Working));
        // Il sonne : il attend, tout de suite.
        assert_eq!(t.output(b"fini\x07", at(9200)), Some(Status::Waiting));
        assert_eq!(t.output(b"encore", at(9300)), Some(Status::Working));
    }

    #[test]
    fn a_bell_that_ends_a_title_sequence_is_not_a_bell() {
        let t0 = Instant::now();
        let mut t = Tracker::new(t0);
        assert_eq!(t.output(b"\x1b]0;titre de la fenetre\x07suite", t0), None);
        assert_eq!(t.status(), Status::Working);
        // La séquence peut être coupée entre deux lectures, et se terminer par ESC \.
        assert_eq!(t.output(b"\x1b]0;tit", t0), None);
        assert_eq!(t.output(b"re\x07", t0), None);
        assert_eq!(t.output(b"\x1b]8;;lien\x1b\\texte", t0), None);
        assert_eq!(t.status(), Status::Working);
        assert_eq!(t.output(b"\x07", t0), Some(Status::Waiting), "un vrai BEL, hors séquence");
    }

    /// Où que tombe la coupure entre deux lectures, même au milieu d'une séquence ou d'un caractère, le
    /// BEL du titre n'est pas une sonnerie et le dernier en est une.
    #[test]
    fn a_bell_is_heard_however_the_output_is_cut() {
        let t0 = Instant::now();
        let output = "\x1b]0;tâche\x07\x1b[1mje travaille…\x1b]8;;lien\x1b\\\x07".as_bytes();
        for size in 1..=output.len() {
            let mut t = Tracker::new(t0);
            let seen: Vec<Status> = output.chunks(size).filter_map(|part| t.output(part, t0)).collect();
            assert_eq!(seen, [Status::Waiting], "lu par {size} octets");
        }
    }

    #[test]
    fn typing_does_not_count_as_work() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut t = Tracker::new(t0);
        assert_eq!(t.tick(at(3000)), Some(Status::Waiting));
        // Écho d'une frappe : toujours en attente.
        t.input(at(4000));
        assert_eq!(t.output(b"a", at(4010)), None);
        assert_eq!(t.status(), Status::Waiting);
        // Entrée, puis la réponse arrive : il travaille.
        t.input(at(5000));
        assert_eq!(t.output(b"\r\n", at(5005)), None);
        assert_eq!(t.output(b"je regarde", at(5400)), Some(Status::Working));
    }

    /// Un faux agent dans un vrai terminal : il écrit, sonne, puis sort.
    #[cfg(not(windows))]
    #[test]
    fn a_fake_agent_writes_rings_then_exits() {
        use crate::terminal::{new_id, Program, Spawn, Terminals};
        use std::sync::{mpsc, Arc};
        let dir = temp_dir();
        let program = Program {
            program: "sh".into(),
            args: vec!["-c".into(), "printf 'je travaille'; sleep 0.5; printf '\\a'; sleep 0.5".into()],
            unset: vec![],
        };
        let (terms, runs) = (Terminals::default(), Arc::new(Runs::default()));
        let id = new_id();
        runs.start("s", &id);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = mpsc::channel();
        let (out_runs, out_seen, out_id) = (runs.clone(), seen.clone(), id.clone());
        terms
            .open(
                &id,
                Spawn { cwd: &dir, cols: 80, rows: 24, program: Some(&program) },
                move |bytes| out_seen.lock().unwrap().extend(out_runs.output("s", &out_id, bytes)),
                move || {
                    let _ = tx.send(());
                },
            )
            .unwrap();
        rx.recv_timeout(Duration::from_secs(20)).expect("le faux agent aurait dû se terminer");
        let replay = String::from_utf8_lossy(&runs.attach("s").unwrap().replay).to_string();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.last(), Some(&Status::Waiting), "il a sonné : il attend. Statuts : {seen:?}, sortie : {replay:?}");
        assert!(replay.contains("je travaille"), "{replay}");
        assert!(runs.exited("s", &id));
        assert!(runs.attach("s").is_none());
        terms.close(&id);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn runs_replay_output_and_ignore_a_replaced_terminal() {
        let runs = Runs::default();
        assert!(runs.attach("s").is_none());
        assert_eq!(runs.start("s", "t1"), None);
        runs.output("s", "t1", b"abc");
        runs.output("s", "t1", b"def");
        let a = runs.attach("s").unwrap();
        assert_eq!((a.term_id.as_str(), a.replay.as_slice(), a.status), ("t1", &b"abcdef"[..], Status::Working));
        // Relancé : l'ancien terminal est à fermer, sa sortie tardive et sa fin ne comptent plus.
        assert_eq!(runs.start("s", "t2").as_deref(), Some("t1"));
        runs.output("s", "t1", b"vieux");
        assert!(!runs.exited("s", "t1"));
        assert!(runs.attach("s").unwrap().replay.is_empty());
        // Le tampon garde la fin de la sortie.
        runs.output("s", "t2", &vec![b'x'; REPLAY_BYTES]);
        runs.output("s", "t2", b"fin");
        let replay = runs.attach("s").unwrap().replay;
        assert_eq!(replay.len(), REPLAY_BYTES);
        assert!(replay.ends_with(b"xfin"));
        assert!(runs.exited("s", "t2"));
        assert!(runs.attach("s").is_none());
        assert_eq!(runs.start("s", "t3"), None);
        assert_eq!(runs.remove("s").as_deref(), Some("t3"));
    }
}
