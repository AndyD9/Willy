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

/// Ce que Willy garde du début et de la fin d'une sortie : une commande bavarde ne remplit pas sa mémoire.
const KEPT: usize = 512 * 1024;

/// Arrête la commande et tout ce qu'elle a lancé si elle n'est pas arrivée au bout.
struct Running(Option<u32>);

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            crate::servers::kill_tree(pid, true);
        }
    }
}

pub(super) async fn bash(args: &Value, root: &Path, cancel: &CancellationToken) -> Result<String> {
    let command = str_arg(args, "command")?;
    let secs = args["timeout_secs"].as_u64().unwrap_or(120).clamp(1, 600);
    let mut shell = shell_command(command);
    crate::servers::isolate(&mut shell);
    let mut child = shell
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let mut running = Running(child.id());
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let all = async { tokio::join!(read_ends(stdout), read_ends(stderr), child.wait()) };
    let (mut out, err, status) = tokio::select! {
        _ = cancel.cancelled() => bail!("interrompu"),
        _ = tokio::time::sleep(Duration::from_secs(secs)) => bail!("délai de {secs} s dépassé, commande arrêtée"),
        all = all => all,
    };
    // Ce qu'elle laisse exprès derrière elle (`… &`, sortie redirigée) continue.
    running.0 = None;
    if !err.trim().is_empty() {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&err);
    }
    Ok(command_report(&out, status?.code()))
}

/// Lit une sortie jusqu'au bout, et n'en garde que le début et la fin si elle est énorme.
async fn read_ends(from: Option<impl tokio::io::AsyncRead + Unpin>) -> String {
    use tokio::io::AsyncReadExt;
    let Some(mut from) = from else { return String::new() };
    let (mut head, mut tail, mut lost) = (Vec::new(), Vec::new(), 0);
    let mut chunk = vec![0; 16 * 1024];
    while let Ok(n @ 1..) = from.read(&mut chunk).await {
        let room = (KEPT - head.len()).min(n);
        head.extend_from_slice(&chunk[..room]);
        tail.extend_from_slice(&chunk[room..n]);
        if tail.len() > 2 * KEPT {
            lost += tail.len() - KEPT;
            tail.drain(..tail.len() - KEPT);
        }
    }
    if lost > 0 {
        head.extend_from_slice(format!("\n… [{lost} octets coupés] …\n").as_bytes());
    }
    head.extend_from_slice(&tail);
    String::from_utf8_lossy(&head).into_owned()
}

/// Ce que `bash` rend au modèle : la sortie (coupée si elle est longue) et le code de sortie,
/// `signal` si la commande a été tuée. Ici et dans la machine de l'Assistant.
pub fn command_report(out: &str, code: Option<i32>) -> String {
    let code = code.map(|c| c.to_string()).unwrap_or_else(|| "signal".into());
    let out = if out.trim().is_empty() { "(aucune sortie)" } else { out.trim_end() };
    format!("{}\n[code de sortie : {code}]", clip(out, 10_000))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    async fn run(command: &str, secs: u64) -> Result<String> {
        bash(&json!({ "command": command, "timeout_secs": secs }), &std::env::temp_dir(), &CancellationToken::new()).await
    }

    /// Le délai passé, ce que la commande a lancé s'arrête aussi.
    #[tokio::test]
    async fn a_command_stopped_takes_its_children_with_it() {
        let file = std::env::temp_dir().join(format!("willy-bash-{}", uuid::Uuid::new_v4()));
        let late = format!("(sleep 2; echo tard > '{}') & wait", file.display());
        assert!(run(&late, 1).await.unwrap_err().to_string().contains("délai de 1 s"));
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert!(!file.exists());
    }

    #[tokio::test]
    async fn a_huge_output_keeps_its_two_ends() {
        let text = read_ends(Some(&[&b"debut"[..], &vec![b'x'; 4 * KEPT], b"fin"].concat()[..])).await;
        assert!(text.starts_with("debut") && text.ends_with("fin") && text.contains("octets coupés") && text.len() < 4 * KEPT);
        let said = run("echo un; echo deux >&2; exit 3", 10).await.unwrap();
        assert_eq!(said, "un\ndeux\n[code de sortie : 3]");
    }
}
