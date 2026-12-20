//! Shell : choix du shell selon le système, et l'outil `bash`.

use super::*;

/// Dossier personnel : HOME, ou USERPROFILE sous Windows.
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)
}

/// Le dossier de l'app dans le dossier personnel (`app_id::HOME_DIR`, `~/.willy`) : configuration
/// MCP globale, skills communs, instructions pour tous les projets, connexions. Les tests en
/// reçoivent un vide, propre au processus, pour ne dépendre de rien de ce que l'utilisateur y a
/// rangé (et ne rien y écrire).
pub fn willy_dir() -> PathBuf {
    #[cfg(test)]
    {
        static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        DIR.get_or_init(|| {
            let dir = std::env::temp_dir().join(format!("willy-home-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).expect("dossier de test");
            dir
        })
        .clone()
    }
    #[cfg(not(test))]
    {
        home_dir().unwrap_or_default().join(crate::app_id::HOME_DIR)
    }
}

/// Drapeau de création d'un processus Windows : pas de fenêtre de console.
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Bash de Git for Windows, s'il est installé.
#[cfg(windows)]
pub(super) fn git_bash() -> Option<PathBuf> {
    ["ProgramFiles", "ProgramW6432", "LocalAppData"]
        .iter()
        .filter_map(std::env::var_os)
        .flat_map(|d| [PathBuf::from(&d).join("Git/bin/bash.exe"), PathBuf::from(&d).join("Programs/Git/bin/bash.exe")])
        .find(|p| p.is_file())
}

/// Le shell qui exécute l'outil `bash`, nommé pour le prompt système.
pub fn shell_name() -> String {
    #[cfg(windows)]
    {
        if git_bash().is_some() { "bash (Git for Windows)".into() } else { "PowerShell".into() }
    }
    #[cfg(not(windows))]
    {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        shell.rsplit('/').next().unwrap_or("sh").to_string()
    }
}

/// Commande qui exécute `command` dans un shell : $SHELL -c sur macOS et Linux ; sous Windows,
/// le bash de Git s'il est là (les modèles écrivent surtout du bash), sinon PowerShell, sans
/// ouvrir de fenêtre de console.
pub fn shell_command(command: &str) -> tokio::process::Command {
    #[cfg(windows)]
    {
        crate::agents::refresh_path();
        let mut c = match git_bash() {
            Some(bash) => {
                let mut c = tokio::process::Command::new(bash);
                c.arg("-c").arg(command);
                c
            }
            None => {
                let mut c = tokio::process::Command::new("powershell.exe");
                c.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
                    .arg(format!("[Console]::OutputEncoding = [Text.Encoding]::UTF8; {command}"));
                c
            }
        };
        c.creation_flags(CREATE_NO_WINDOW);
        c
    }
    #[cfg(not(windows))]
    {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        let mut c = tokio::process::Command::new(shell);
        c.arg("-c").arg(command);
        c
    }
}

pub(super) async fn bash(args: &Value, root: &Path, cancel: &CancellationToken) -> Result<String> {
    let command = str_arg(args, "command")?;
    let secs = args["timeout_secs"].as_u64().unwrap_or(120).clamp(1, 600);
    let child = shell_command(command)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let output = tokio::select! {
        _ = cancel.cancelled() => bail!("interrompu"),
        _ = tokio::time::sleep(Duration::from_secs(secs)) => bail!("délai de {secs} s dépassé, commande arrêtée"),
        o = child.wait_with_output() => o?,
    };
    let mut out = String::from_utf8_lossy(&output.stdout).to_string();
    let err = String::from_utf8_lossy(&output.stderr);
    if !err.trim().is_empty() {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&err);
    }
    Ok(command_report(&out, output.status.code()))
}

/// Ce que `bash` rend au modèle : la sortie (coupée si elle est longue) et le code de sortie,
/// `signal` si la commande a été tuée. Ici et dans la machine de l'Assistant.
pub fn command_report(out: &str, code: Option<i32>) -> String {
    let code = code.map(|c| c.to_string()).unwrap_or_else(|| "signal".into());
    let out = if out.trim().is_empty() { "(aucune sortie)" } else { out.trim_end() };
    format!("{}\n[code de sortie : {code}]", clip(out, 10_000))
}
