//! `willy run` : Willy sans fenêtre, lancé comme un script par un autre programme (Claude Code,
//! un orchestrateur, un cron…). Il lit un fichier d'instructions, travaille dans le dossier
//! indiqué sans poser de question, et rend un résumé à celui qui l'a lancé.
//!
//! - avancement sur la sortie d'erreur, résumé final sur la sortie standard (ou en JSON) ;
//! - la session est enregistrée comme les autres : on peut la rouvrir dans l'app ;
//! - codes de sortie : 0 terminé, 1 erreur, 2 mauvais arguments, 3 plan resté inachevé.

use crate::agent::{self, Ctx};
use crate::state::AppState;
use crate::store::Store;
use crate::tools;
use crate::types::*;
use anyhow::{anyhow, bail, Context as _, Result};
use serde_json::json;
use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

const HELP: &str = "\
Willy sans fenêtre : exécute les instructions d'un fichier et affiche un résumé à la fin.

Usage : willy run <instructions.md | -> [options]

  <instructions.md>   fichier d'instructions (Markdown ou texte) ; « - » pour lire l'entrée standard
  --dir <dossier>     dossier du projet (par défaut : le dossier courant)
  --mode <mode>       ce que Willy peut faire sans demander :
                        read  lecture seule
                        auto  modifier les fichiers, pas de commandes shell (par défaut)
                        full  tout, commandes shell comprises
                        yolo  comme full ; la session s'affiche en Yolo dans l'app
  --json              résultat en JSON : status, summary, files_changed, session_id, plan
  --out <fichier>     écrit aussi le résultat dans ce fichier
  --quiet             n'affiche pas l'avancement
  --verbose           affiche aussi le texte du modèle au fil de l'eau

Personne ne peut répondre pendant le travail : ce que le mode n'autorise pas est refusé, et
l'agent fait sans ou le signale dans son résumé. Le modèle et le serveur sont ceux des réglages
de l'app. La session reste visible dans l'app.

Codes de sortie : 0 terminé, 1 erreur, 2 mauvais arguments, 3 plan resté inachevé.
";

struct Args {
    file: String,
    dir: PathBuf,
    mode: String,
    json: bool,
    out: Option<PathBuf>,
    quiet: bool,
    verbose: bool,
}

fn parse(args: &[String]) -> Result<Option<Args>> {
    let mut file = None;
    let mut dir = None;
    let mut mode = "auto".to_string();
    let (mut json, mut quiet, mut verbose) = (false, false, false);
    let mut out = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |name: &str| it.next().cloned().ok_or_else(|| anyhow!("{name} attend une valeur"));
        match a.as_str() {
            "-h" | "--help" => return Ok(None),
            "--dir" => dir = Some(PathBuf::from(value("--dir")?)),
            "--mode" => mode = value("--mode")?,
            "--out" => out = Some(PathBuf::from(value("--out")?)),
            "--json" => json = true,
            "--quiet" => quiet = true,
            "--verbose" => verbose = true,
            s if s.starts_with("--") => bail!("option inconnue : {s}"),
            s if file.is_none() => file = Some(s.to_string()),
            s => bail!("argument en trop : {s}"),
        }
    }
    let mode = match mode.as_str() {
        "read" | "manual" => "manual",
        "auto" => "auto",
        "full" => "full",
        "yolo" => "yolo",
        m => bail!("mode inconnu : {m} (read, auto, full ou yolo)"),
    }
    .to_string();
    let file = file.ok_or_else(|| anyhow!("il manque le fichier d'instructions"))?;
    let dir = match dir {
        Some(d) => d,
        None => std::env::current_dir()?,
    };
    Ok(Some(Args { file, dir, mode, json, out, quiet, verbose }))
}

/// Identifiant de l'app, celui de `tauri.conf.json` (un test vérifie qu'ils restent égaux).
const APP_ID: &str = "dev.willyagent.app";

/// Dossier de données de l'app, le même que celui de la fenêtre (`app_data_dir` de Tauri).
/// `WILLY_DATA_DIR` le remplace (tests, installations portables).
fn data_dir() -> Result<PathBuf> {
    if let Some(d) = std::env::var_os("WILLY_DATA_DIR") {
        return Ok(PathBuf::from(d));
    }
    let base = if cfg!(target_os = "macos") {
        tools::home_dir().map(|h| h.join("Library/Application Support"))
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| tools::home_dir().map(|h| h.join(".local/share")))
    };
    Ok(base.ok_or_else(|| anyhow!("dossier de données introuvable"))?.join(APP_ID))
}

/// Première ligne non vide, sans marques Markdown : titre de la session.
fn title_of(text: &str) -> String {
    let line = text.lines().map(|l| l.trim().trim_start_matches('#').trim()).find(|l| !l.is_empty()).unwrap_or("Script");
    format!("Script : {}", line.chars().take(60).collect::<String>())
}

/// Une ligne d'avancement sur la sortie d'erreur.
fn progress(env: &EventEnvelope, verbose: bool) {
    let pad = if env.parent.is_some() { "    ↳ " } else { "  • " };
    let line = match &env.event {
        AgentEvent::ToolCall { name, arguments, .. } => {
            let args = tools::parse_args(arguments).unwrap_or_default();
            let (title, _) = tools::describe(name, &args);
            format!("{pad}{title}")
        }
        AgentEvent::ToolResult { content, is_error: true, .. } => {
            format!("{pad}erreur : {}", content.lines().next().unwrap_or(""))
        }
        AgentEvent::Plan { items } => {
            let done = items.iter().filter(|i| i.status == "completed").count();
            format!("  Plan : {done}/{} étapes", items.len())
        }
        AgentEvent::Compacting => "  … résumé du contexte".into(),
        AgentEvent::Notice { message } => format!("  ! {message}"),
        AgentEvent::Error { message } => format!("  ✗ {message}"),
        AgentEvent::TextDelta { text } if verbose && env.parent.is_none() => {
            eprint!("{text}");
            return;
        }
        AgentEvent::AssistantEnd if verbose && env.parent.is_none() => String::new(),
        _ => return,
    };
    eprintln!("{line}");
}

/// Point d'entrée de `willy run`. Renvoie le code de sortie.
pub fn main(args: &[String]) -> i32 {
    attach_console();
    let args = match parse(args) {
        Ok(Some(a)) => a,
        Ok(None) => {
            print!("{HELP}");
            return 0;
        }
        Err(e) => {
            eprintln!("willy run : {e:#}\n\n{HELP}");
            return 2;
        }
    };
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("willy run : {e}");
            return 1;
        }
    };
    runtime.block_on(run(args))
}

async fn run(args: Args) -> i32 {
    let (json_out, out_file, quiet) = (args.json, args.out.clone(), args.quiet);
    let result = match data_dir() {
        Ok(data) => execute(args, data).await,
        Err(e) => Err(e),
    };
    let (code, text) = match result {
        Ok(r) => {
            let code = if r.unfinished { 3 } else { 0 };
            let text = if json_out {
                serde_json::to_string_pretty(&json!({
                    "status": if r.unfinished { "unfinished" } else { "done" },
                    "summary": r.summary,
                    "files_changed": r.files,
                    "plan": r.plan,
                    "session_id": r.session_id,
                }))
                .unwrap_or_default()
            } else {
                r.summary
            };
            (code, text)
        }
        Err(e) => {
            let text = if json_out {
                serde_json::to_string_pretty(&json!({ "status": "error", "error": format!("{e:#}") })).unwrap_or_default()
            } else {
                String::new()
            };
            if !quiet || !json_out {
                eprintln!("willy run : {e:#}");
            }
            (1, text)
        }
    };
    if !text.is_empty() {
        println!("{text}");
        let _ = std::io::stdout().flush();
    }
    if let Some(path) = &out_file
        && let Err(e) = std::fs::write(path, format!("{text}\n"))
    {
        eprintln!("willy run : écriture de {} impossible : {e}", path.display());
    }
    code
}

struct Outcome {
    summary: String,
    files: Vec<String>,
    plan: Vec<TodoItem>,
    session_id: String,
    unfinished: bool,
}

async fn execute(args: Args, data: PathBuf) -> Result<Outcome> {
    let text = if args.file == "-" {
        if std::io::stdin().is_terminal() {
            bail!("« - » lit les instructions sur l'entrée standard, mais rien n'y est envoyé");
        }
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        s
    } else {
        std::fs::read_to_string(&args.file).with_context(|| format!("lecture de {}", args.file))?
    };
    if text.trim().is_empty() {
        bail!("le fichier d'instructions est vide");
    }
    let dir = std::fs::canonicalize(&args.dir).with_context(|| format!("dossier {}", args.dir.display()))?;
    if !dir.is_dir() {
        bail!("{} n'est pas un dossier", dir.display());
    }

    std::fs::create_dir_all(&data)?;
    let store = Store::open(&crate::database_path(&data))?;
    let settings = store.settings()?;
    if settings.endpoint(RoleName::Main).model.trim().is_empty() {
        bail!("aucun modèle choisi : ouvre les réglages de Willy");
    }
    let project = store.add_project(&dir.to_string_lossy())?;
    let session = store.create_session(&project.id)?;
    store.pin_session_mode(&session.id, &args.mode)?;
    store.rename_session(&session.id, &title_of(&text))?;
    let state = Arc::new(AppState::headless(store, data));

    let cancel = CancellationToken::new();
    let on_signal = cancel.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            eprintln!("\n  Interruption…");
            on_signal.cancel();
        }
    });
    let (quiet, verbose) = (args.quiet, args.verbose);
    let ctx = Ctx {
        emitter: Arc::new(move |env: EventEnvelope| {
            if !quiet {
                progress(&env, verbose);
            }
        }),
        state: state.clone(),
        session_id: session.id.clone(),
        root: dir.clone(),
        settings,
        cancel: cancel.clone(),
    };
    if !quiet {
        eprintln!("Willy · {} · mode {} · session {}", dir.display(), args.mode, session.id);
    }
    let (ctx, _) = agent::with_live_servers(ctx).await;
    let summary = agent::run_script(&ctx, text).await;
    // Le navigateur sans fenêtre de la session ne doit pas survivre à la commande.
    state.browsers.close_all();
    if cancel.is_cancelled() {
        bail!("interrompu");
    }
    let summary = summary?;
    let plan = state.store.plan(&session.id).unwrap_or_default();
    let unfinished = plan.iter().any(|i| i.status != "completed" && i.status != "skipped");
    Ok(Outcome { summary, files: agent::files_changed(&ctx), plan, session_id: session.id, unfinished })
}

/// Windows : l'app est compilée sans console ; on se rattache à celle du terminal appelant
/// pour que la sortie s'y affiche. Sans terminal (sortie redirigée), rien à faire.
#[cfg(windows)]
fn attach_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_console() {}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// Sans fenêtre, Willy doit lire la même base que l'app : même identifiant que Tauri.
    #[test]
    fn app_id_matches_tauri_config() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(conf["identifier"], APP_ID);
    }

    #[test]
    fn arguments_are_parsed_with_safe_defaults() {
        let a = parse(&args(&["tache.md", "--dir", "/tmp", "--json"])).unwrap().unwrap();
        assert_eq!((a.file.as_str(), a.mode.as_str(), a.json), ("tache.md", "auto", true));
        assert_eq!(parse(&args(&["t.md", "--mode", "read"])).unwrap().unwrap().mode, "manual");
        assert!(parse(&args(&["t.md", "--mode", "root"])).is_err());
        assert!(parse(&args(&["--json"])).is_err());
        assert!(parse(&args(&["--help"])).unwrap().is_none());
    }

    use crate::mock_llm::{MockLlm, Reply};

    /// Le modèle écrit `hello.txt`, puis résume ce qu'il a fait (ou ce qui a été refusé).
    async fn writer() -> MockLlm {
        MockLlm::start(|req, _| {
            let messages = req["messages"].as_array().cloned().unwrap_or_default();
            match messages.iter().rev().find(|m| m["role"] == "tool") {
                None => Reply::call("write_file", json!({"path": "hello.txt", "content": "bonjour\n"})),
                Some(t) if t["content"].as_str().unwrap_or("").contains("refusée") => {
                    Reply::text("Résumé : écriture refusée, hello.txt reste à créer.")
                }
                Some(_) => Reply::text("Résumé : j'ai créé hello.txt."),
            }
        })
        .await
    }

    /// Un projet vide, un dossier de données réglé sur `mock`, et `willy run` dans ce mode.
    async fn run_in(mock: &MockLlm, mode: &str) -> (Result<Outcome>, PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("willy-run-{}", uuid::Uuid::new_v4()));
        let (project, data) = (base.join("projet"), base.join("data"));
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let mut settings = Settings::single("openai", &mock.url, "mock", 32768);
        settings.permission_mode = "manual".into();
        Store::open(&crate::database_path(&data)).unwrap().save_settings(&settings).unwrap();
        let file = base.join("instructions.md");
        std::fs::write(&file, "# Dire bonjour\n\nCrée hello.txt.").unwrap();
        let args = Args {
            file: file.to_string_lossy().into(),
            dir: project.clone(),
            mode: mode.into(),
            json: true,
            out: None,
            quiet: true,
            verbose: false,
        };
        (execute(args, data.clone()).await, project, data)
    }

    #[tokio::test]
    async fn a_script_runs_to_its_summary() {
        let mock = writer().await;
        let (outcome, project, data) = run_in(&mock, "auto").await;
        let outcome = outcome.unwrap();
        assert_eq!(outcome.summary, "Résumé : j'ai créé hello.txt.");
        assert_eq!(std::fs::read_to_string(project.join("hello.txt")).unwrap(), "bonjour\n");
        assert!(outcome.files.iter().any(|f| f.ends_with("hello.txt")), "fichiers : {:?}", outcome.files);
        assert!(!outcome.unfinished);
        // La session est enregistrée pour l'app, avec son mode, sans toucher au mode par défaut.
        let store = Store::open(&crate::database_path(&data)).unwrap();
        let session = store.session(&outcome.session_id).unwrap();
        assert_eq!(session.permission_mode.as_deref(), Some("auto"));
        assert_eq!(session.title, "Script : Dire bonjour");
        assert_eq!(store.settings().unwrap().permission_mode, "manual");
        // Le modèle a reçu la consigne du mode autonome.
        let first = mock.requests.lock().unwrap()[0].to_string();
        assert!(first.contains("Autonomous mode"), "consigne absente");
        std::fs::remove_dir_all(project.parent().unwrap()).ok();
    }

    #[tokio::test]
    async fn what_the_mode_forbids_is_refused_without_waiting() {
        let mock = writer().await;
        let (outcome, project, _) = run_in(&mock, "manual").await;
        let outcome = outcome.unwrap();
        assert_eq!(outcome.summary, "Résumé : écriture refusée, hello.txt reste à créer.");
        assert!(!project.join("hello.txt").exists());
        assert!(outcome.files.is_empty());
        std::fs::remove_dir_all(project.parent().unwrap()).ok();
    }

    #[test]
    fn title_comes_from_the_first_line() {
        assert_eq!(title_of("\n# Ajouter les tests\n\nDétails"), "Script : Ajouter les tests");
    }
}
