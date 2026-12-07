//! Terminal intégré : un vrai pseudo-terminal (PTY) par onglet, affiché avec xterm.js.

use anyhow::{anyhow, Result};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Mutex;

pub struct Terminal {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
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
        let cmd = CommandBuilder::new("powershell.exe");
        #[cfg(not(windows))]
        let mut cmd = {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
            let mut c = CommandBuilder::new(shell);
            c.arg("-l");
            c
        };
        #[cfg(windows)]
        let mut cmd = cmd;
        cmd.cwd(cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        let child = pty.slave.spawn_command(cmd)?;
        drop(pty.slave);
        let mut reader = pty.master.try_clone_reader()?;
        let writer = pty.master.take_writer()?;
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
        self.map.lock().unwrap().insert(id.clone(), Terminal { master: pty.master, writer, child });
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
        t.master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })?;
        Ok(())
    }

    pub fn close(&self, id: &str) {
        if let Some(mut t) = self.map.lock().unwrap().remove(id) {
            let _ = t.child.kill();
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
        terms.write(&id, b"ls; echo fin-$((40+2)); exit\n").unwrap();
        rx.recv_timeout(Duration::from_secs(20)).expect("le shell aurait dû se terminer");
        let text = String::from_utf8_lossy(&out.lock().unwrap()).to_string();
        assert!(text.contains("marqueur.txt"), "sortie : {text}");
        assert!(text.contains("fin-42"));
        terms.close(&id);
        std::fs::remove_dir_all(&dir).ok();
    }
}
