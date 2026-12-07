//! Terminal intégré : un vrai pseudo-terminal (PTY) par onglet, affiché avec xterm.js.

use anyhow::{anyhow, Result};
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

pub struct Terminal {
    /// Relâché sous Windows quand le shell se termine (voir `open`).
    master: Arc<Mutex<Option<Box<dyn MasterPty + Send>>>>,
    writer: Box<dyn Write + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
}

#[derive(Default)]
pub struct Terminals {
    map: Mutex<HashMap<String, Terminal>>,
}

impl Terminals {
    /// Ouvre un shell dans `cwd`. La sortie est transmise par `on_output` depuis un fil dédié,
    /// puis `on_exit` est appelé quand le shell se termine.
    pub fn open(
        &self,
        cwd: &Path,
        cols: u16,
        rows: u16,
        on_output: impl Fn(&[u8]) + Send + 'static,
        on_exit: impl FnOnce() + Send + 'static,
    ) -> Result<String> {
        let pty = native_pty_system().openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })?;
        #[cfg(windows)]
        let mut cmd = CommandBuilder::new("powershell.exe");
        #[cfg(not(windows))]
        let mut cmd = {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
            let mut c = CommandBuilder::new(shell);
            c.arg("-l");
            c
        };
        cmd.cwd(cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        let mut child = pty.slave.spawn_command(cmd)?;
        drop(pty.slave);
        let mut reader = pty.master.try_clone_reader()?;
        let writer = pty.master.take_writer()?;
        let killer = child.clone_killer();
        let master = Arc::new(Mutex::new(Some(pty.master)));
        // Attend la fin du shell. Sous Windows, la sortie d'un ConPTY ne se ferme qu'avec lui :
        // sans le relâcher, la lecture attendrait sans fin et `on_exit` ne viendrait jamais.
        let held = master.clone();
        std::thread::spawn(move || {
            let _ = child.wait();
            if cfg!(windows) {
                let pty = held.lock().unwrap().take();
                drop(pty);
            }
        });
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => on_output(&buf[..n]),
                }
            }
            on_exit();
        });
        let id = uuid::Uuid::new_v4().to_string();
        self.map.lock().unwrap().insert(id.clone(), Terminal { master, writer, killer });
        Ok(id)
    }

    pub fn write(&self, id: &str, data: &[u8]) -> Result<()> {
        let mut map = self.map.lock().unwrap();
        let t = map.get_mut(id).ok_or_else(|| anyhow!("terminal fermé"))?;
        t.writer.write_all(data)?;
        t.writer.flush()?;
        Ok(())
    }

    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> Result<()> {
        let map = self.map.lock().unwrap();
        let t = map.get(id).ok_or_else(|| anyhow!("terminal fermé"))?;
        let master = t.master.lock().unwrap();
        master.as_ref().ok_or_else(|| anyhow!("terminal fermé"))?.resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        Ok(())
    }

    pub fn close(&self, id: &str) {
        if let Some(mut t) = self.map.lock().unwrap().remove(id) {
            let _ = t.killer.kill();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    #[test]
    fn runs_a_command_in_the_given_folder() {
        let dir = std::env::temp_dir().join(format!("willy-term-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("marqueur.txt"), "").unwrap();
        let terms = Terminals::default();
        let out = Arc::new(Mutex::new(Vec::<u8>::new()));
        let (tx, rx) = mpsc::channel();
        let sink = out.clone();
        let id = terms
            .open(&dir, 100, 30, move |b| sink.lock().unwrap().extend_from_slice(b), move || {
                let _ = tx.send(());
            })
            .unwrap();
        terms.resize(&id, 120, 40).unwrap();
        if cfg!(windows) {
            // Au démarrage, ConPTY demande la position du curseur (ESC[6n) et attend la réponse
            // avant de lancer le shell. Dans l'app, xterm.js répond tout seul.
            terms.write(&id, b"\x1b[1;1R").unwrap();
        }
        // \r comme xterm.js pour Entrée. La ligne marche aussi dans PowerShell (Windows).
        terms.write(&id, b"ls; echo fin-$((40+2)); exit\r").unwrap();
        let exited = rx.recv_timeout(Duration::from_secs(20));
        let text = String::from_utf8_lossy(&out.lock().unwrap()).to_string();
        assert!(exited.is_ok(), "le shell aurait dû se terminer ; sortie : {text:?}");
        assert!(text.contains("marqueur.txt"), "sortie : {text}");
        assert!(text.contains("fin-42"));
        terms.close(&id);
        std::fs::remove_dir_all(&dir).ok();
    }
}
