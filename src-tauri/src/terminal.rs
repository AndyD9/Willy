//! Terminal intégré : un vrai pseudo-terminal (PTY) par onglet, affiché avec xterm.js.

use anyhow::{Result, anyhow};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};

pub struct Terminal {
    /// Relâché sous Windows quand le programme se termine (voir `start`).
    master: Arc<Mutex<Option<Box<dyn MasterPty + Send>>>>,
    /// La frappe, écrite par un fil à part : un programme qui ne lit plus son entrée bloquerait sinon
    /// celui de la fenêtre (gros collage), et avec lui tous les terminaux.
    input: mpsc::Sender<Vec<u8>>,
    /// Oublié dès que le programme est terminé : son numéro peut alors servir à un autre processus, que
    /// fermer le terminal tuerait à sa place.
    killer: Arc<Mutex<Option<Box<dyn ChildKiller + Send + Sync>>>>,
}

/// Programme lancé dans le terminal à la place du shell (un agent CLI).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    /// Nom ou chemin du programme, comme on le tape dans un terminal.
    pub program: String,
    pub args: Vec<String>,
    /// Variables d'environnement retirées avant de le lancer.
    pub unset: Vec<String>,
}

/// Ce qu'on ouvre : où, à quelle taille, et quoi (`None` = le shell de l'utilisateur).
pub struct Spawn<'a> {
    pub cwd: &'a Path,
    pub cols: u16,
    pub rows: u16,
    pub program: Option<&'a Program>,
}

/// Id d'un nouveau terminal, choisi par l'appelant pour pouvoir s'en servir dès la première sortie.
pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Ce que le shell de connexion exécute pour lancer un programme : retirer les variables
/// demandées (après ses fichiers de démarrage, qui ont pu les poser), puis laisser la place
/// au programme.
#[cfg(not(windows))]
fn launch_script(unset: &[String], fish: bool) -> String {
    if fish {
        let unsets: String = unset.iter().map(|k| format!("set -e {k}; ")).collect();
        return format!("{unsets}exec $argv");
    }
    if unset.is_empty() {
        return "exec \"$@\"".into();
    }
    format!("unset {}; exec \"$@\"", unset.join(" "))
}

/// Le shell de l'utilisateur. Sans `SHELL` (certains lanceurs de bureau Linux ne la posent pas),
/// celui que le système a sûrement : zsh sur macOS, sh ailleurs, où zsh manque souvent.
#[cfg(not(windows))]
pub fn user_shell() -> String {
    shell_from(std::env::var_os("SHELL"))
}

#[cfg(not(windows))]
fn shell_from(var: Option<std::ffi::OsString>) -> String {
    match var.map(|v| v.to_string_lossy().into_owned()) {
        Some(shell) if !shell.is_empty() => shell,
        _ if cfg!(target_os = "macos") => "/bin/zsh".into(),
        _ => "/bin/sh".into(),
    }
}

/// Options qui font exécuter un script au shell comme le ferait le terminal de l'utilisateur :
/// shell de connexion et interactif. Une app lancée du Dock n'a pas le PATH du terminal, et nvm
/// ou Homebrew le posent souvent dans le fichier de démarrage des shells interactifs.
#[cfg(not(windows))]
pub const RUN_SCRIPT: [&str; 3] = ["-l", "-i", "-c"];

/// Ce qu'il faut exécuter pour lancer le programme comme le ferait le terminal de l'utilisateur :
/// par son shell de connexion, qui retire d'abord les variables demandées. Sert au terminal
/// (`command`) et aux CLI lancés sans terminal (`agents/chat.rs`).
#[cfg(not(windows))]
pub fn argv(p: &Program) -> Vec<String> {
    let shell = user_shell();
    let fish = Path::new(&shell).file_name().is_some_and(|n| n == "fish");
    let mut v = vec![shell];
    v.extend(RUN_SCRIPT.map(String::from));
    v.push(launch_script(&p.unset, fish));
    if !fish {
        // Premier argument après le script : `$0`, pas un argument du programme.
        v.push("willy".into());
    }
    v.push(p.program.clone());
    v.extend(p.args.iter().cloned());
    v
}

#[cfg(windows)]
pub fn argv(p: &Program) -> Vec<String> {
    // Les CLI installés par npm sont des `.cmd` : ils se lancent par cmd.exe.
    let lower = p.program.to_lowercase();
    let mut v = if lower.ends_with(".cmd") || lower.ends_with(".bat") { vec!["cmd.exe".into(), "/C".into()] } else { vec![] };
    v.push(p.program.clone());
    v.extend(p.args.iter().cloned());
    v
}

/// La commande du terminal : le shell de l'utilisateur, ou un programme lancé par lui.
fn command(program: Option<&Program>) -> CommandBuilder {
    // CommandBuilder copie l'environnement de Willy : le PATH à jour d'abord (Windows).
    crate::agents::refresh_path();
    let Some(p) = program else {
        #[cfg(windows)]
        return CommandBuilder::new("powershell.exe");
        #[cfg(not(windows))]
        {
            let mut c = CommandBuilder::new(user_shell());
            c.arg("-l");
            return c;
        }
    };
    let argv = argv(p);
    let mut c = CommandBuilder::new(&argv[0]);
    c.args(&argv[1..]);
    for key in &p.unset {
        c.env_remove(key);
    }
    c
}

/// Transmet la sortie jusqu'à sa fin. Une lecture interrompue par un signal n'est pas la fin : elle se
/// reprend.
fn forward(mut reader: impl Read, on_output: impl Fn(&[u8])) {
    let mut buf = [0u8; 8192];
    loop {
        match reader.read(&mut buf) {
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Ok(0) | Err(_) => break,
            Ok(n) => on_output(&buf[..n]),
        }
    }
}

#[derive(Default)]
pub struct Terminals {
    map: Mutex<HashMap<String, Terminal>>,
}

impl Terminals {
    /// Ouvre le terminal `id` (voir `new_id`) : un shell, ou le programme demandé. La sortie est
    /// transmise par `on_output` depuis un fil dédié, puis `on_exit` est appelé quand le
    /// programme se termine.
    pub fn open(
        &self,
        id: &str,
        spawn: Spawn,
        on_output: impl Fn(&[u8]) + Send + 'static,
        on_exit: impl FnOnce() + Send + 'static,
    ) -> Result<()> {
        self.start(id, command(spawn.program), &spawn, on_output, on_exit)
    }

    fn start(
        &self,
        id: &str,
        mut cmd: CommandBuilder,
        spawn: &Spawn,
        on_output: impl Fn(&[u8]) + Send + 'static,
        on_exit: impl FnOnce() + Send + 'static,
    ) -> Result<()> {
        let (rows, cols) = (spawn.rows, spawn.cols);
        let pty = native_pty_system().openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })?;
        cmd.cwd(spawn.cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        // Les tests ne dépendent pas de la configuration de qui les lance : son `.zshrc` peut écrire ce qu'il
        // veut, quand il veut, ou poser une question (mise à jour d'oh-my-zsh).
        #[cfg(test)]
        cmd.env("ZDOTDIR", crate::testing::zsh_dir());
        let mut child = pty.slave.spawn_command(cmd)?;
        drop(pty.slave);
        let reader = pty.master.try_clone_reader()?;
        let mut writer = pty.master.take_writer()?;
        let killer = Arc::new(Mutex::new(Some(child.clone_killer())));
        let master = Arc::new(Mutex::new(Some(pty.master)));
        // Attend la fin du programme. Sous Windows, la sortie d'un ConPTY ne se ferme qu'avec lui :
        // sans le relâcher, la lecture attendrait sans fin et `on_exit` ne viendrait jamais.
        let (held, alive) = (master.clone(), killer.clone());
        std::thread::spawn(move || {
            let _ = child.wait();
            alive.lock().unwrap().take();
            if cfg!(windows) {
                let pty = held.lock().unwrap().take();
                drop(pty);
            }
        });
        std::thread::spawn(move || {
            forward(reader, on_output);
            on_exit();
        });
        let (input, typed) = mpsc::channel::<Vec<u8>>();
        // S'arrête quand le terminal est fermé, ou quand le programme ne peut plus rien recevoir.
        std::thread::spawn(move || {
            for data in typed {
                if writer.write_all(&data).and_then(|()| writer.flush()).is_err() {
                    break;
                }
            }
        });
        self.map.lock().unwrap().insert(id.to_string(), Terminal { master, input, killer });
        Ok(())
    }

    pub fn write(&self, id: &str, data: &[u8]) -> Result<()> {
        let map = self.map.lock().unwrap();
        let t = map.get(id).ok_or_else(|| anyhow!("terminal fermé"))?;
        t.input.send(data.to_vec()).map_err(|_| anyhow!("terminal fermé"))
    }

    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> Result<()> {
        let map = self.map.lock().unwrap();
        let t = map.get(id).ok_or_else(|| anyhow!("terminal fermé"))?;
        let master = t.master.lock().unwrap();
        master.as_ref().ok_or_else(|| anyhow!("terminal fermé"))?.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })?;
        Ok(())
    }

    pub fn close(&self, id: &str) {
        if let Some(t) = self.map.lock().unwrap().remove(id)
            && let Some(killer) = t.killer.lock().unwrap().as_mut()
        {
            let _ = killer.kill();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;
    use std::time::Duration;

    #[cfg(not(windows))]
    #[test]
    fn without_shell_a_shell_the_system_has() {
        assert_eq!(shell_from(Some("/usr/bin/fish".into())), "/usr/bin/fish");
        let default = if cfg!(target_os = "macos") { "/bin/zsh" } else { "/bin/sh" };
        assert_eq!(shell_from(None), default);
        assert_eq!(shell_from(Some("".into())), default);
        assert!(std::path::Path::new(default).exists());
    }

    /// Un signal reçu pendant la lecture ne coupe pas la sortie, et la fin en est bien une.
    #[test]
    fn an_interrupted_read_is_not_the_end() {
        struct Steps(Vec<std::io::Result<&'static [u8]>>);
        impl Read for Steps {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let bytes = self.0.remove(0)?;
                buf[..bytes.len()].copy_from_slice(bytes);
                Ok(bytes.len())
            }
        }
        let steps = Steps(vec![Ok(b"avant"), Err(ErrorKind::Interrupted.into()), Ok(b"\x07"), Ok(b""), Ok(b"jamais lu")]);
        let out = Mutex::new(Vec::new());
        forward(steps, |b| out.lock().unwrap().extend_from_slice(b));
        assert_eq!(out.into_inner().unwrap(), b"avant\x07");
    }

    /// Un programme terminé n'est plus visé par la fermeture de son terminal.
    #[cfg(not(windows))]
    #[test]
    fn a_finished_program_is_no_longer_a_target() {
        let dir = temp_dir();
        let program = Program { program: "true".into(), ..Default::default() };
        let terms = Terminals::default();
        let id = new_id();
        terms.open(&id, Spawn { cwd: &dir, cols: 80, rows: 24, program: Some(&program) }, |_| {}, || {}).unwrap();
        let killer = terms.map.lock().unwrap()[&id].killer.clone();
        let started = std::time::Instant::now();
        while killer.lock().unwrap().is_some() {
            assert!(started.elapsed() < Duration::from_secs(20), "le programme aurait dû se terminer");
            std::thread::sleep(Duration::from_millis(5));
        }
        terms.close(&id);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Attend la fin du terminal et renvoie tout ce qu'il a écrit.
    fn output_of(open: impl FnOnce(Box<dyn Fn(&[u8]) + Send>, Box<dyn FnOnce() + Send>)) -> String {
        let out = Arc::new(Mutex::new(Vec::<u8>::new()));
        let (tx, rx) = mpsc::channel();
        let sink = out.clone();
        open(
            Box::new(move |b| sink.lock().unwrap().extend_from_slice(b)),
            Box::new(move || {
                let _ = tx.send(());
            }),
        );
        let exited = rx.recv_timeout(Duration::from_secs(20));
        let text = String::from_utf8_lossy(&out.lock().unwrap()).to_string();
        assert!(exited.is_ok(), "le terminal aurait dû se terminer ; sortie : {text:?}");
        text
    }

    #[test]
    fn runs_a_command_in_the_given_folder() {
        let dir = temp_dir();
        std::fs::write(dir.join("marqueur.txt"), "").unwrap();
        let terms = Terminals::default();
        let id = new_id();
        let text = output_of(|on_output, on_exit| {
            terms.open(&id, Spawn { cwd: &dir, cols: 100, rows: 30, program: None }, on_output, on_exit).unwrap();
            terms.resize(&id, 120, 40).unwrap();
            if cfg!(windows) {
                // Au démarrage, ConPTY demande la position du curseur (ESC[6n) et attend la réponse
                // avant de lancer le shell. Dans l'app, xterm.js répond tout seul.
                terms.write(&id, b"\x1b[1;1R").unwrap();
            }
            // \r comme xterm.js pour Entrée. La ligne marche aussi dans PowerShell (Windows).
            terms.write(&id, b"ls; echo fin-$((40+2)); exit\r").unwrap();
        });
        assert!(text.contains("marqueur.txt"), "sortie : {text}");
        assert!(text.contains("fin-42"));
        terms.close(&id);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Un programme à la place du shell : il reçoit ses arguments tels quels, tourne dans le
    /// dossier demandé, et ne voit pas les variables retirées.
    #[cfg(not(windows))]
    #[test]
    fn runs_a_program_instead_of_the_shell_without_the_removed_variables() {
        let dir = temp_dir();
        std::fs::write(dir.join("marqueur.txt"), "").unwrap();
        let program = Program {
            program: "sh".into(),
            args: vec![
                "-c".into(),
                "ls; echo \"cle=${WILLY_TEST_KEY:-absente} gardee=$WILLY_TEST_KEPT arg=$1\"".into(),
                "sh".into(),
                "deux mots".into(),
            ],
            unset: vec!["WILLY_TEST_KEY".into()],
        };
        let terms = Terminals::default();
        let id = new_id();
        let text = output_of(|on_output, on_exit| {
            let spawn = Spawn { cwd: &dir, cols: 100, rows: 30, program: Some(&program) };
            let mut cmd = command(spawn.program);
            // Comme si le shell de l'utilisateur exportait ces variables.
            cmd.env("WILLY_TEST_KEY", "secret");
            cmd.env("WILLY_TEST_KEPT", "oui");
            terms.start(&id, cmd, &spawn, on_output, on_exit).unwrap();
        });
        assert!(text.contains("marqueur.txt"), "sortie : {text}");
        assert!(text.contains("cle=absente gardee=oui arg=deux mots"), "sortie : {text}");
        terms.close(&id);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Un programme qui ne lit pas son entrée ne bloque ni celui qui colle, ni la fermeture.
    #[cfg(not(windows))]
    #[test]
    fn a_large_paste_never_blocks() {
        let dir = temp_dir();
        let program = Program { program: "sleep".into(), args: vec!["30".into()], unset: vec![] };
        let terms = Terminals::default();
        let id = new_id();
        terms.open(&id, Spawn { cwd: &dir, cols: 80, rows: 24, program: Some(&program) }, |_| {}, || {}).unwrap();
        let started = std::time::Instant::now();
        terms.write(&id, &vec![b'x'; 4 << 20]).unwrap();
        terms.close(&id);
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[cfg(not(windows))]
    #[test]
    fn the_launch_script_removes_variables_then_hands_over() {
        let keys = ["A_KEY".to_string(), "B_KEY".to_string()];
        assert_eq!(launch_script(&keys, false), "unset A_KEY B_KEY; exec \"$@\"");
        assert_eq!(launch_script(&[], false), "exec \"$@\"");
        assert_eq!(launch_script(&keys, true), "set -e A_KEY; set -e B_KEY; exec $argv");
    }
}
