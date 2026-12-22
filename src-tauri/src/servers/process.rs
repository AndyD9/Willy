//! Le processus d'un serveur et tous ceux qu'il lance (`npm run dev` → node → vite) : les arrêter
//! ensemble, et reconnaître après un redémarrage de Willy ceux qu'il a laissés.
//!
//! Sous macOS et Linux le serveur a son propre groupe de processus : un signal au groupe atteint
//! toute la descendance. Sous Windows, `taskkill /T` suit l'arbre depuis le processus lancé.

#[cfg(windows)]
use std::os::windows::process::CommandExt as _;

/// Le serveur dans son propre groupe, pour pouvoir arrêter sa descendance avec lui.
pub fn isolate(cmd: &mut tokio::process::Command) {
    #[cfg(unix)]
    cmd.process_group(0);
    #[cfg(not(unix))]
    let _ = cmd;
}

/// Arrête le processus `pid` et ceux qu'il a lancés : poliment (`force` = false, le serveur peut
/// finir proprement), ou tout de suite.
pub fn kill_tree(pid: u32, force: bool) {
    #[cfg(unix)]
    {
        let Ok(group) = libc::pid_t::try_from(pid) else { return };
        // SAFETY : killpg n'a pas d'autre effet que d'envoyer le signal au groupe.
        unsafe {
            libc::killpg(group, if force { libc::SIGKILL } else { libc::SIGTERM });
        }
    }
    #[cfg(windows)]
    {
        let mut cmd = std::process::Command::new("taskkill");
        cmd.args(["/T", "/PID", &pid.to_string()]);
        if force {
            cmd.arg("/F");
        }
        let _ = cmd
            .creation_flags(crate::tools::CREATE_NO_WINDOW)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

/// Heure de démarrage du processus, telle que le système la donne : avec son numéro, elle le
/// désigne sans erreur possible (un numéro libéré peut resservir à un autre programme).
pub fn started_at(pid: u32) -> Option<String> {
    #[cfg(unix)]
    let out = std::process::Command::new("ps").args(["-o", "lstart=", "-p", &pid.to_string()]).output().ok()?;
    #[cfg(windows)]
    let out = std::process::Command::new("powershell.exe")
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
        .arg(format!("(Get-Process -Id {pid}).StartTime.Ticks"))
        .creation_flags(crate::tools::CREATE_NO_WINDOW)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !text.is_empty()).then_some(text)
}

/// Arrête ce qui reste d'un serveur qu'un Willy arrêté brutalement a laissé tourner.
pub fn kill_leftover(pid: u32, started: &str) {
    match started_at(pid) {
        // Le processus lancé tourne encore : c'est bien lui s'il a démarré à la même heure.
        Some(now) if now == started => kill_tree(pid, true),
        Some(_) => {}
        // Il s'est arrêté : sous macOS et Linux son groupe peut encore avoir des membres (vite
        // sans npm), et un numéro de groupe ne resert pas tant qu'il en a.
        None => {
            #[cfg(unix)]
            kill_tree(pid, true);
        }
    }
}
