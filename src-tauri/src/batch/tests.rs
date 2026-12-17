use super::*;
use crate::bots::ZABRICO;
#[cfg(unix)]
use crate::mock_llm::{MockLlm, Reply};
use crate::store::Store;
use crate::worktree::git;
#[cfg(unix)]
use serde_json::Value;
use std::path::Path;

/// Un dépôt git avec un premier commit, et l'état de l'application dessus.
struct Fixture {
    tmp: PathBuf,
    repo: PathBuf,
    state: Arc<AppState>,
    project: String,
}

impl Fixture {
    fn new(settings: Settings) -> Self {
        let tmp = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        let repo = tmp.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]).unwrap();
        git(&repo, &["config", "user.email", "test@example.com"]).unwrap();
        git(&repo, &["config", "user.name", "Test"]).unwrap();
        // Git pour Windows convertit par défaut les fins de ligne en CRLF dans le dossier : les
        // tests comparent le contenu des fichiers, ils ne doivent pas dépendre de ce réglage.
        git(&repo, &["config", "core.autocrlf", "false"]).unwrap();
        std::fs::write(repo.join("a.txt"), "un\n").unwrap();
        git(&repo, &["add", "."]).unwrap();
        git(&repo, &["commit", "-q", "-m", "init"]).unwrap();
        let store = Store::open(&tmp.join("t.db")).unwrap();
        store.save_settings(&settings).unwrap();
        let project = store.add_project(repo.to_str().unwrap()).unwrap().id;
        Fixture { state: Arc::new(AppState::new(store, tmp.clone())), tmp, repo, project }
    }

    /// Une session isolée dont l'agent a écrit ce fichier, sans le commiter.
    async fn session_that_wrote(&self, path: &str, content: &str) -> Session {
        let s = runner::create_session(&self.state, &self.project, true).await.unwrap();
        std::fs::write(Path::new(s.worktree.as_ref().unwrap()).join(path), content).unwrap();
        s
    }

    /// Attend la fin des tours du lot (seul le test avec un faux CLI en lance).
    #[cfg(unix)]
    async fn idle(&self, sessions: &[Session]) {
        for _ in 0..2000 {
            if sessions.iter().all(|s| !self.state.is_running(&s.id)) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("les tours du lot ne se terminent pas");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.tmp).ok();
    }
}

/// Un faux CLI qui écrit un fichier dans son dossier de travail et répond.
#[cfg(unix)]
fn fake_cli(dir: &Path) -> ExternalAgent {
    use std::os::unix::fs::PermissionsExt;
    let cli = dir.join("faux-cli");
    let script = r#"#!/bin/sh
IFS= read -r heard
printf '%s\n' "$heard" > "$(dirname "$0")/heard.log"
echo '{"type":"system","subtype":"init","session_id":"s","model":"faux"}'
echo "du cli" > cli.txt
echo '{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Fait par le CLI."}]},"parent_tool_use_id":null}'
echo '{"type":"result","subtype":"success","is_error":false,"result":"Fait par le CLI."}'
"#;
    std::fs::write(&cli, script).unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    ExternalAgent {
        id: "faux".into(),
        name: "Faux CLI".into(),
        command: cli.to_string_lossy().into(),
        args: vec!["--session-id".into(), "{session}".into()],
        resume_args: vec!["--resume".into(), "{session}".into()],
        chat: crate::agents::chat::CLAUDE.into(),
        ..Default::default()
    }
}

/// La même demande part chez le modèle local et chez un bot en CLI : deux sessions isolées du même
/// lot, chacune avec son bot, sa branche et son travail, sans toucher au dossier du projet.
#[cfg(unix)]
#[tokio::test]
async fn a_request_goes_to_each_bot_in_its_own_worktree() {
    let mock = MockLlm::start(|req: &Value, _| {
        let done = req["messages"].as_array().unwrap().iter().any(|m| m["role"] == "tool");
        match (req["tools"].is_array(), done) {
            (true, false) => Reply::call("write_file", serde_json::json!({"path": "local.txt", "content": "du modèle local\n"})),
            _ => Reply::text("Fait par le modèle local."),
        }
    })
    .await;
    let mut settings = Settings::single("openai", &mock.url, "mock", 32768);
    settings.permission_mode = "full".into();
    let tools = std::env::temp_dir().join(format!("willy-test-cli-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tools).unwrap();
    let cli = fake_cli(&tools);
    settings.bots.push(crate::bots::Bot::for_agent(&cli));
    settings.agents.push(cli);
    let f = Fixture::new(settings);

    let sessions = launch(&f.state, &f.project, vec![ZABRICO.into(), "faux".into()], "Écris un fichier.".into()).await.unwrap();
    f.idle(&sessions).await;

    let sessions: Vec<Session> = sessions.iter().map(|s| f.state.store.session(&s.id).unwrap()).collect();
    assert_eq!(sessions.iter().map(|s| s.bots.join(" ")).collect::<Vec<_>>(), [ZABRICO, "faux"]);
    assert!(sessions[0].batch.is_some() && sessions[0].batch == sessions[1].batch);
    assert_ne!(sessions[0].branch, sessions[1].branch);
    let batch = f.state.store.batch_sessions(sessions[0].batch.as_ref().unwrap()).unwrap();
    assert_eq!(batch.iter().map(|s| &s.id).collect::<Vec<_>>(), sessions.iter().map(|s| &s.id).collect::<Vec<_>>());
    // Chacun a reçu la demande et travaillé dans son propre dossier.
    for s in &sessions {
        let first = &f.state.store.all_messages(&s.id).unwrap()[0].message;
        assert_eq!((first.role.as_str(), first.content.as_str()), ("user", "Écris un fichier."));
    }
    let (local, cli) = (Path::new(sessions[0].worktree.as_ref().unwrap()), Path::new(sessions[1].worktree.as_ref().unwrap()));
    assert!(local.join("local.txt").exists() && !local.join("cli.txt").exists());
    assert!(cli.join("cli.txt").exists() && !cli.join("local.txt").exists());
    assert!(!f.repo.join("local.txt").exists() && !f.repo.join("cli.txt").exists());
    assert!(std::fs::read_to_string(tools.join("heard.log")).unwrap().contains("Écris un fichier."));
    std::fs::remove_dir_all(&tools).ok();
}

/// Un lot refusé ne laisse ni session ni worktree derrière lui.
#[tokio::test]
async fn a_refused_batch_creates_nothing() {
    let mut settings = test_settings();
    let terminal = ExternalAgent { id: "term".into(), name: "Terminal seul".into(), ..Default::default() };
    settings.bots.push(crate::bots::Bot::for_agent(&terminal));
    settings.agents.push(terminal);
    let f = Fixture::new(settings);
    let refused = |bots: &[&str]| {
        let bots = bots.iter().map(|b| b.to_string()).collect();
        let (state, project) = (f.state.clone(), f.project.clone());
        async move { launch(&state, &project, bots, "x".into()).await.err().unwrap().to_string() }
    };
    assert!(refused(&[ZABRICO]).await.contains("au moins deux bots"));
    assert!(refused(&[ZABRICO, ZABRICO]).await.contains("qu'une fois"));
    assert!(refused(&[ZABRICO, "inconnu"]).await.contains("bot inconnu"));
    assert!(refused(&[ZABRICO, "term"]).await.contains("que dans son terminal"));
    assert!(f.state.store.sessions(&f.project).unwrap().is_empty());
    assert!(!f.tmp.join("worktrees").exists());
}

/// Garder une session : son travail est commité sur sa branche, la branche est fusionnée dans
/// celle du projet, et les autres sessions du lot sont rendues pour être supprimées.
#[tokio::test]
async fn keeping_a_session_merges_its_branch_into_the_project() {
    let f = Fixture::new(test_settings());
    let kept = f.session_that_wrote("b.txt", "gardé\n").await;
    let other = f.session_that_wrote("c.txt", "pas gardé\n").await;
    for s in [&kept, &other] {
        f.state.store.set_batch(&s.id, "lot").unwrap();
    }
    f.state.store.rename_session(&kept.id, "Ajoute b").unwrap();

    let done = keep(&f.state, &kept.id).await.unwrap();
    assert_eq!((done.branch.as_str(), done.into.as_str()), (kept.branch.as_deref().unwrap(), "main"));
    assert_eq!(done.others.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), [other.id.as_str()]);
    assert_eq!(std::fs::read_to_string(f.repo.join("b.txt")).unwrap(), "gardé\n");
    assert!(!f.repo.join("c.txt").exists());
    // Un commit de fusion, avec le commit de la session et celui du projet pour parents.
    let log = git(&f.repo, &["log", "--format=%s"]).unwrap();
    let subjects: Vec<&str> = log.lines().collect();
    assert_eq!(subjects[0], format!("Fusion de {} : Ajoute b", done.branch));
    assert!(subjects.len() == 3 && subjects.contains(&"Ajoute b") && subjects.contains(&"init"), "{log}");
    // Une seconde fois, il n'y a plus rien à fusionner.
    assert!(keep(&f.state, &kept.id).await.err().unwrap().to_string().contains("rien à fusionner"));
}

/// Un conflit n'abîme rien : la fusion est annulée et le projet reste comme il était.
#[tokio::test]
async fn a_conflict_leaves_the_project_untouched() {
    let f = Fixture::new(test_settings());
    let s = f.session_that_wrote("a.txt", "version de la session\n").await;
    std::fs::write(f.repo.join("a.txt"), "version du projet\n").unwrap();
    git(&f.repo, &["commit", "-q", "-am", "entre-temps"]).unwrap();

    let err = keep(&f.state, &s.id).await.err().unwrap().to_string();
    assert!(err.contains("Conflit") && err.contains("la fusion est annulée"), "{err}");
    assert_eq!(std::fs::read_to_string(f.repo.join("a.txt")).unwrap(), "version du projet\n");
    assert!(git(&f.repo, &["status", "--porcelain"]).unwrap().trim().is_empty());
    // Une session non isolée n'a rien à fusionner.
    let plain = runner::create_session(&f.state, &f.project, false).await.unwrap();
    assert!(keep(&f.state, &plain.id).await.err().unwrap().to_string().contains("n'est pas isolée"));
}
