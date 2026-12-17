//! Garder le Mac éveillé tant que Willy est ouvert : endormi, il ne travaille pas, manque les
//! réveils des objectifs et ne répond pas à distance. C'est `caffeinate`, livré avec macOS, qui
//! s'en charge : l'écran peut s'éteindre, et un portable fermé s'endort quand même.

use std::process::Child;
use std::sync::Mutex;

/// Le réglage « Garder ce Mac éveillé » en action.
#[derive(Default)]
pub struct Awake {
    holder: Mutex<Option<Child>>,
}

impl Awake {
    /// Suit le réglage. Sans effet hors de macOS, où il n'est pas proposé.
    pub fn set(&self, on: bool) -> std::io::Result<()> {
        let mut holder = self.holder.lock().unwrap();
        // Arrêté de l'extérieur : il est à relancer.
        if let Some(child) = holder.as_mut()
            && child.try_wait()?.is_some()
        {
            *holder = None;
        }
        if on && holder.is_none() {
            *holder = hold()?;
        } else if !on && let Some(mut child) = holder.take() {
            child.kill()?;
            child.wait()?;
        }
        Ok(())
    }
}

/// `-i` : pas de veille par inactivité. `-w` : il s'arrête avec Willy, même après un plantage.
#[cfg(target_os = "macos")]
fn hold() -> std::io::Result<Option<Child>> {
    use std::process::{Command, Stdio};
    Command::new("/usr/bin/caffeinate")
        .args(["-i", "-w", &std::process::id().to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(Some)
}

#[cfg(not(target_os = "macos"))]
fn hold() -> std::io::Result<Option<Child>> {
    Ok(None)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// Le système dit lui-même qui l'empêche de dormir.
    fn assertions() -> String {
        let out = std::process::Command::new("/usr/bin/pmset").args(["-g", "assertions"]).output().unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    #[test]
    fn the_mac_is_kept_awake_then_released() {
        let awake = Awake::default();
        awake.set(true).unwrap();
        let pid = awake.holder.lock().unwrap().as_ref().unwrap().id();
        awake.set(true).unwrap();
        assert_eq!(awake.holder.lock().unwrap().as_ref().unwrap().id(), pid, "un seul gardien");
        let held = format!("pid {pid}(caffeinate)");
        let seen = (0..50).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            assertions().lines().any(|l| l.contains(&held) && l.contains("PreventUserIdleSystemSleep"))
        });
        assert!(seen, "{}", assertions());
        awake.set(false).unwrap();
        assert!(awake.holder.lock().unwrap().is_none());
        assert!(!assertions().contains(&held), "le Mac peut dormir à nouveau");
    }
}
