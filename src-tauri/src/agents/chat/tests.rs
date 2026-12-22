use super::*;

#[test]
fn willys_modes_map_to_claude_codes() {
    assert_eq!(permission_mode("manual"), "default");
    assert_eq!(permission_mode("auto"), "acceptEdits");
    assert_eq!(permission_mode("full"), "bypassPermissions");
    assert_eq!(permission_mode("yolo"), "bypassPermissions");
}

// ---------- processus, avec un faux CLI ----------

#[cfg(unix)]
mod process {
    use super::*;
    use crate::agents::shown::kind;
    use crate::state::{AppState, Decision, Verdict};
    use crate::store::Store;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use tokio_util::sync::CancellationToken;

    /// Début commun des faux CLI : ils notent leurs arguments et ce qu'ils reçoivent, et tiennent
    /// compte, comme le vrai, de la conversation déjà ouverte ou non.
    const HEAD: &str = r#"#!/bin/sh
here="$(dirname "$0")"
echo "$*" >> "$here/args.log"
case " $* " in
  *" --resume "*) [ -f "$here/known" ] || { echo "No conversation found with session ID: x" >&2; exit 1; } ;;
  *) [ ! -f "$here/known" ] || { echo "Error: Session ID x is already in use." >&2; exit 1; } ;;
esac
touch "$here/known"
hear() { IFS= read -r heard; printf '%s\n' "$heard" >> "$here/input.log"; }
hear
echo '{"type":"system","subtype":"init","session_id":"s","model":"faux"}'
"#;

    struct Fixture {
        dir: PathBuf,
        state: Arc<AppState>,
        agent: ExternalAgent,
        session: String,
        events: Arc<Mutex<Vec<EventEnvelope>>>,
    }

    impl Fixture {
        fn new(script: &str) -> Self {
            use std::os::unix::fs::PermissionsExt;
            let dir = crate::testing::temp_dir();
            let tools = dir.join("outils");
            std::fs::create_dir_all(&tools).unwrap();
            let cli = tools.join("faux-claude");
            std::fs::write(&cli, format!("{HEAD}{script}")).unwrap();
            std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
            let agent = ExternalAgent {
                id: "faux".into(),
                name: "Faux CLI".into(),
                command: cli.to_string_lossy().into(),
                args: vec!["--session-id".into(), "{session}".into()],
                resume_args: vec!["--resume".into(), "{session}".into()],
                chat: CLAUDE.into(),
                ..Default::default()
            };
            let store = Store::open(&dir.join("t.db")).unwrap();
            let mut settings = test_settings();
            settings.agents.push(agent.clone());
            settings.bots.push(crate::bots::Bot::for_agent(&agent));
            settings.permission_mode = "manual".into();
            store.save_settings(&settings).unwrap();
            let project = store.add_project(dir.to_str().unwrap()).unwrap();
            let session = store.create_session(&project.id).unwrap();
            store.choose_only(&session.id, "faux").unwrap();
            let state = Arc::new(AppState::new(store, dir.clone()));
            Fixture { dir, state, agent, session: session.id, events: Arc::default() }
        }

        /// Le vrai Claude Code, sur son plus petit modèle.
        fn real() -> Self {
            let mut f = Fixture::new("");
            f.agent = crate::agents::presets().into_iter().find(|a| a.id == "claude").unwrap();
            for args in [&mut f.agent.args, &mut f.agent.resume_args] {
                args.splice(0..0, ["--model".to_string(), "haiku".to_string()]);
            }
            f
        }

        /// Un tour déjà mené par le modèle local : la demande, sa réponse, et le fichier qu'il a écrit.
        fn local_turn(&self, asked: &str, answered: &str, path: &str, content: &str) {
            std::fs::write(self.dir.join(path), content).unwrap();
            let arguments = serde_json::json!({ "path": path, "content": content }).to_string();
            let write = ToolCall { id: "w1".into(), name: "write_file".into(), arguments };
            let reply = Message { tool_calls: vec![write], ..Message::assistant(answered.into()) };
            for m in [Message::user(asked.into()), reply, Message::tool_result("w1", "write_file", "ok".into(), false)] {
                self.state.store.add_message(&self.session, None, &m).unwrap();
            }
        }

        fn ctx(&self) -> Ctx {
            let sink = self.events.clone();
            Ctx {
                emitter: Arc::new(move |e| sink.lock().unwrap().push(e)),
                state: self.state.clone(),
                session_id: self.session.clone(),
                bot: self.state.store.session(&self.session).unwrap().lead.unwrap(),
                writes: true,
                root: self.dir.clone(),
                settings: self.state.store.settings().unwrap(),
                cancel: CancellationToken::new(),
            }
        }

        async fn turn(&self, text: &str) {
            run_turn(self.ctx(), self.agent.clone(), text.into()).await
        }

        fn seen(&self) -> Vec<String> {
            self.events.lock().unwrap().iter().map(|e| kind(&e.event)).collect()
        }

        fn log(&self, name: &str) -> String {
            std::fs::read_to_string(self.dir.join("outils").join(name)).unwrap_or_default()
        }

        /// Répond à la prochaine demande d'autorisation, comme le ferait l'utilisateur.
        fn answer(&self, verdict: Verdict) -> tokio::task::JoinHandle<()> {
            let state = self.state.clone();
            tokio::spawn(async move {
                loop {
                    let asked = state.pending.lock().unwrap().drain().next();
                    if let Some((_, tx)) = asked {
                        let _ = tx.send(Decision::from_user(verdict));
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.dir).ok();
        }
    }

    const READS_A_FILE: &str = r#"
echo '{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Je "}},"parent_tool_use_id":null}'
echo '{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"lis."}},"parent_tool_use_id":null}'
echo '{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Je lis."}]},"parent_tool_use_id":null}'
printf '{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"%s/notes.txt"}}]},"parent_tool_use_id":null}\n' "$(pwd -P)"
echo '{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"1: pamplemousse"}]},"parent_tool_use_id":null}'
echo '{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Le mot est pamplemousse."}]},"parent_tool_use_id":null}'
echo '{"type":"result","subtype":"success","is_error":false,"result":"Le mot est pamplemousse."}'
"#;

    /// Un tour : la réponse du CLI s'affiche et s'enregistre comme celle du modèle local, et le
    /// tour suivant reprend la même conversation.
    #[tokio::test]
    async fn a_turn_shows_the_cli_answer_in_the_thread() {
        let f = Fixture::new(READS_A_FILE);
        f.turn("Quel est le mot ?").await;
        assert_eq!(
            f.seen(),
            [
                "TurnStart",
                "user Quel est le mot ?",
                "text Je ",
                "text lis.",
                "end",
                "end",
                r#"call read_file {"path":"notes.txt"}"#,
                "result false 1: pamplemousse",
                "text Le mot est pamplemousse.",
                "end",
                "TurnEnd Done false",
            ]
        );
        let stored = f.state.store.all_messages(&f.session).unwrap();
        let roles: Vec<&str> = stored.iter().map(|m| m.message.role.as_str()).collect();
        assert_eq!(roles, ["user", "assistant", "assistant", "tool", "assistant"]);
        assert_eq!(stored[2].message.tool_calls[0].name, "read_file");
        let session = f.state.store.session(&f.session).unwrap();
        let conversation = f.state.store.memory(&f.session, "faux").unwrap().conversation.unwrap();
        assert_eq!(session.title, "Quel est le mot ?");
        assert!(!f.state.is_running(&f.session));
        assert!(f.log("input.log").contains(r#""content":"Quel est le mot ?""#), "{}", f.log("input.log"));

        f.turn("Encore").await;
        let args = f.log("args.log");
        let (first, second) = args.trim().split_once('\n').unwrap();
        assert!(first.starts_with("-p --input-format stream-json") && first.ends_with(&format!("--session-id {conversation}")), "{first}");
        assert!(first.contains("--permission-prompt-tool stdio --permission-mode default"), "{first}");
        // Ni questions à choix, ni outils de l'app elle-même.
        assert!(first.contains(&format!("--disallowedTools AskUserQuestion,mcp__{} ", app_id::MCP_NAME)), "{first}");
        assert!(second.ends_with(&format!("--resume {conversation}")), "{second}");
        assert_eq!(f.seen().iter().filter(|e| e.starts_with("Error")).count(), 0, "{:?}", f.seen());
    }

    const WRITES_A_FILE: &str = r#"
echo '{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Write","input":{"file_path":"note.txt","content":"ok"}}]},"parent_tool_use_id":null}'
echo '{"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Write","input":{"file_path":"note.txt","content":"ok"},"tool_use_id":"t1"}}'
hear
case "$heard" in
  *'"behavior":"allow"'*) echo '{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"écrit"}]},"parent_tool_use_id":null}' ;;
  *) echo '{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"refusé","is_error":true}]},"parent_tool_use_id":null}' ;;
esac
echo '{"type":"result","subtype":"success","is_error":false,"result":""}'
"#;

    const READS_TWICE: &str = r#"
echo '{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Je regarde."}]},"parent_tool_use_id":null}'
echo '{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"notes.txt"}}]},"parent_tool_use_id":null}'
echo '{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"t2","name":"WebSearch","input":{"query":"pamplemousse"}}]},"parent_tool_use_id":null}'
echo '{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"1: pamplemousse"}]},"parent_tool_use_id":null}'
echo '{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t2","content":"un agrume"}]},"parent_tool_use_id":null}'
echo '{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Le mot est pamplemousse."}]},"parent_tool_use_id":null}'
echo '{"type":"result","subtype":"success","is_error":false,"result":"Le mot est pamplemousse."}'
"#;

    /// Changer de bot en cours de conversation : le modèle local reprend ce que l'agent CLI a
    /// fait, sous la forme que son serveur attend, prévenu que ce n'était pas lui.
    #[tokio::test]
    async fn the_local_model_takes_over_the_conversation() {
        use crate::mock_llm::{MockLlm, Reply};
        let f = Fixture::new(READS_TWICE);
        f.turn("Quel est le mot ?").await;
        let stored = f.state.store.all_messages(&f.session).unwrap();
        let signed = |m: &StoredMessage| m.message.bot.as_deref() == (m.message.role != "user").then_some("faux");
        assert!(stored.iter().all(signed), "chaque réponse porte son auteur");

        // L'utilisateur passe au modèle local.
        let mock = MockLlm::start(|_: &Value, _| Reply::text("Je continue.")).await;
        let mut settings = Settings::single("openai", &mock.url, "mock", 32768);
        settings.bots.push(crate::bots::Bot::for_agent(&f.agent));
        f.state.store.save_settings(&settings).unwrap();
        f.state.store.set_lead(&f.session, crate::bots::ZABRICO).unwrap();
        crate::agent::run_turn(f.ctx(), "Continue sans lui.".into(), vec![]).await;

        let last_request = || mock.requests.lock().unwrap().last().unwrap()["messages"].as_array().unwrap().clone();
        let sent = last_request();
        let shape: Vec<String> = sent
            .iter()
            .map(|m| {
                format!("{}{}", m["role"].as_str().unwrap(), m["tool_calls"].as_array().map_or(String::new(), |c| format!("+{}", c.len())))
            })
            .collect();
        // Ce que le CLI a dit et fait lui arrive signé, pas comme ses propres réponses.
        assert_eq!(shape, ["system", "user"], "{sent:#?}");
        let told = sent[1]["content"].as_str().unwrap().to_string();
        for expected in ["User: Quel est le mot ?\nFaux CLI: Je regarde.\n  → read_file notes.txt", "User: Continue sans lui."] {
            assert!(told.contains(expected), "il manque « {expected} » dans :\n{told}");
        }

        // Au tour suivant, ce début ne change pas, et le
        // modèle local relit sa réponse comme la sienne.
        crate::agent::run_turn(f.ctx(), "Encore.".into(), vec![]).await;
        let sent = last_request();
        assert!(told.starts_with(sent[1]["content"].as_str().unwrap()), "{sent:#?}");
        assert_eq!((&sent[2]["role"], &sent[2]["content"]), (&json!("assistant"), &json!("Je continue.")));
        let stored = f.state.store.all_messages(&f.session).unwrap();
        assert_eq!(stored.last().unwrap().message.bot.as_deref(), Some(crate::bots::ZABRICO));
        assert_eq!(stored.last().unwrap().message.content, "Je continue.");
    }

    /// L'autre sens : l'agent CLI prend une conversation que le modèle local a menée. Son message
    /// commence par le compte rendu de ce qu'il a manqué ; rien de cela n'est enregistré.
    #[tokio::test]
    async fn the_cli_takes_over_with_an_account_of_what_it_missed() {
        let f = Fixture::new(READS_A_FILE);
        let store = &f.state.store;
        // La session a commencé avec le modèle local, puis l'utilisateur la confie au CLI.
        store.set_lead(&f.session, crate::bots::ZABRICO).unwrap();
        f.local_turn("Écris le lexer", "Voilà le lexer.", "lexer.rs", "x");
        store.set_lead(&f.session, "faux").unwrap();
        f.turn("Relis ce qu'il a fait.").await;

        let heard: Value = serde_json::from_str(f.log("input.log").lines().next().unwrap()).unwrap();
        let heard = heard["message"]["content"].as_str().unwrap();
        assert!(heard.starts_with("[Willy] You are joining a conversation"), "{heard}");
        for expected in
            ["User: Écris le lexer", "Zabrico: Voilà le lexer.", "→ write_file lexer.rs", "Files written or edited meanwhile: lexer.rs"]
        {
            assert!(heard.contains(expected), "il manque « {expected} » dans :\n{heard}");
        }
        assert!(heard.ends_with("The user's message:\n\nRelis ce qu'il a fait."), "{heard}");
        // Le fil le dit, et le message enregistré reste celui de l'utilisateur.
        assert!(
            f.seen().iter().any(|e| e.contains("notice Faux CLI arrive dans la conversation") && e.contains("(3 messages)")),
            "{:?}",
            f.seen()
        );
        let stored = store.all_messages(&f.session).unwrap();
        assert_eq!(stored[3].message.content, "Relis ce qu'il a fait.");

        // Au tour suivant il sait tout : plus de compte rendu, seulement qui est là.
        f.turn("Encore.").await;
        let input = f.log("input.log");
        let again: Value = serde_json::from_str(input.lines().last().unwrap()).unwrap();
        let again = again["message"]["content"].as_str().unwrap();
        assert!(again.starts_with("[Willy] You are Faux CLI. Also in this conversation, besides the user: Zabrico."), "{again}");
        assert!(again.ends_with("The user's message:\n\nEncore."), "{again}");
    }

    /// Sans clavier, le CLI n'a que des outils de lecture, quel que soit le mode de la session ; ce
    /// qu'il demanderait d'autre est refusé sans déranger l'utilisateur. Cité par un autre bot, il
    /// répond sans qu'un message de l'utilisateur s'ajoute au fil.
    #[tokio::test]
    async fn without_the_keyboard_the_cli_can_only_read() {
        let f = Fixture::new(WRITES_A_FILE);
        let store = &f.state.store;
        store.set_lead(&f.session, crate::bots::ZABRICO).unwrap();
        f.local_turn("Écris le lexer", "Voilà. @Faux CLI relis.", "lexer.rs", "x");
        store.set_session_mode(&f.session, "full").unwrap();
        let reader = || Ctx { bot: "faux".into(), writes: false, ..f.ctx() };
        run_turn(reader(), f.agent.clone(), Cue::Turn { by: crate::rounds::By::Bot(crate::bots::ZABRICO.into()) }).await;

        let args = f.log("args.log");
        assert!(args.contains("--tools Read,Grep,Glob,WebFetch,WebSearch --strict-mcp-config"), "{args}");
        assert!(args.contains("--permission-mode default") && !args.contains("bypassPermissions"), "{args}");
        let seen = f.seen();
        assert!(!seen.iter().any(|e| e.contains("PermissionRequest")), "{seen:?}");
        assert!(seen.contains(&"result true refusé".to_string()), "{seen:?}");
        let heard: Value = serde_json::from_str(f.log("input.log").lines().next().unwrap()).unwrap();
        let heard = heard["message"]["content"].as_str().unwrap();
        assert!(heard.contains("User: Écris le lexer") && heard.contains("Zabrico holds the keyboard"), "{heard}");
        assert!(heard.ends_with("It is your turn: Zabrico called you in its last answer. Reply to it."), "{heard}");
        assert_eq!(store.all_messages(&f.session).unwrap().iter().filter(|m| m.message.role == "user").count(), 1);

        // Avec le clavier, il retrouve tous ses outils et le mode de la session.
        std::fs::remove_file(f.dir.join("outils/args.log")).unwrap();
        let answered = f.answer(Verdict::Allow);
        run_turn(Ctx { bot: "faux".into(), ..f.ctx() }, f.agent.clone(), "Écris".into()).await;
        answered.await.unwrap();
        let args = f.log("args.log");
        assert!(!args.contains("--tools") && args.contains("bypassPermissions"), "{args}");
    }

    /// La fiche et le modèle du bot partent avec sa commande.
    #[tokio::test]
    async fn the_cli_gets_the_card_and_the_model_of_its_bot() {
        let f = Fixture::new(READS_A_FILE);
        let mut settings = f.state.store.settings().unwrap();
        let bot = settings.bots.iter_mut().find(|b| b.id == "faux").unwrap();
        bot.card = "Tu relis le code.".into();
        bot.engine = crate::bots::Engine::Cli { agent: "faux".into(), model: "petit".into() };
        f.state.store.save_settings(&settings).unwrap();
        f.turn("Quel est le mot ?").await;
        let args = f.log("args.log");
        assert!(args.contains("--append-system-prompt In this conversation you are Faux CLI"), "{args}");
        assert!(args.contains("as the user wrote it: Tu relis le code.") && args.contains("--model petit"), "{args}");
    }

    /// La même bascule avec un vrai modèle local (Ollama par défaut, voir `test_settings`) : il
    /// accepte l'historique laissé par l'agent CLI et s'en sert.
    /// `cargo test real_local_model -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn real_local_model_takes_over_the_conversation() {
        let f = Fixture::new(READS_TWICE);
        std::fs::write(f.dir.join("notes.txt"), "pamplemousse\n").unwrap();
        f.turn("Quel est le mot ?").await;
        let mut settings = test_settings();
        settings.bots.push(crate::bots::Bot::for_agent(&f.agent));
        f.state.store.save_settings(&settings).unwrap();
        f.state.store.set_lead(&f.session, crate::bots::ZABRICO).unwrap();
        crate::agent::run_turn(f.ctx(), "Quel mot l'autre agent a-t-il trouvé ? Réponds par ce seul mot.".into(), vec![]).await;
        let seen = f.seen();
        assert_eq!(seen.iter().filter(|e| e.starts_with("Error")).count(), 0, "{seen:#?}");
        let stored = f.state.store.all_messages(&f.session).unwrap();
        let answer = &stored.last().unwrap().message;
        for m in &stored {
            let calls: Vec<&str> = m.message.tool_calls.iter().map(|t| t.name.as_str()).collect();
            println!("{:?} {} {calls:?} {}", m.message.bot, m.message.role, m.message.content.chars().take(100).collect::<String>());
        }
        assert_eq!((answer.role.as_str(), answer.bot.as_deref()), ("assistant", Some(crate::bots::ZABRICO)));
        assert!(answer.content.to_lowercase().contains("pamplemousse"), "{}", answer.content);
    }

    /// Le CLI demande s'il peut écrire : la question est posée dans le fil, et la réponse de
    /// l'utilisateur lui revient.
    #[tokio::test]
    async fn the_user_answers_the_cli_permission_requests() {
        let f = Fixture::new(WRITES_A_FILE);
        let answered = f.answer(Verdict::Allow);
        f.turn("Écris la note").await;
        answered.await.unwrap();
        let seen = f.seen();
        assert!(seen.iter().any(|e| e.contains("Écrire note.txt\"") && e.contains("ordinary: true")), "{seen:?}");
        assert!(seen.iter().any(|e| e.contains("PermissionResolved") && e.contains("allowed: true")), "{seen:?}");
        assert!(seen.contains(&"result false écrit".to_string()), "{seen:?}");
        let reply = f.log("input.log").lines().last().unwrap().to_string();
        let reply: Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(reply["type"], "control_response");
        assert_eq!(reply["response"]["request_id"], "r1");
        assert_eq!(reply["response"]["response"]["updatedInput"], json!({"file_path":"note.txt","content":"ok"}));

        // Refus : le CLI reçoit la raison.
        let f = Fixture::new(WRITES_A_FILE);
        let answered = f.answer(Verdict::Deny);
        f.turn("Écris la note").await;
        answered.await.unwrap();
        assert!(f.seen().contains(&"result true refusé".to_string()), "{:?}", f.seen());
        let reply: Value = serde_json::from_str(f.log("input.log").lines().last().unwrap()).unwrap();
        assert_eq!(reply["response"]["response"]["behavior"], "deny");
        assert!(reply["response"]["response"]["message"].as_str().unwrap().contains("refusé"), "{reply}");

        // « Toujours » : la demande suivante pour le même outil passe sans question.
        let f = Fixture::new(WRITES_A_FILE);
        let answered = f.answer(Verdict::Always);
        f.turn("Écris la note").await;
        answered.await.unwrap();
        f.turn("Encore").await;
        let asked = f.seen().iter().filter(|e| e.contains("PermissionRequest")).count();
        assert_eq!(asked, 1, "{:?}", f.seen());
        assert_eq!(f.seen().iter().filter(|e| *e == "result false écrit").count(), 2);

        // Hors du projet, Claude Code écrirait sans que Willy l'en empêche : la question le dit, et
        // « toujours » n'y suffit pas.
        let f = Fixture::new(&WRITES_A_FILE.replace("note.txt", "/etc/ailleurs"));
        f.state.session(&f.session, |s| s.always_allowed.insert("write_file".into()));
        let answered = f.answer(Verdict::Deny);
        f.turn("Écris la note").await;
        answered.await.unwrap();
        let seen = f.seen();
        assert!(seen.iter().any(|e| e.contains("Écrire /etc/ailleurs (hors du projet)") && e.contains("ordinary: false")), "{seen:?}");
    }

    /// Willy croit la conversation neuve alors que le CLI la connaît déjà (ouverte dans son
    /// terminal) : il la reprend au lieu d'échouer.
    #[tokio::test]
    async fn a_conversation_the_cli_already_knows_is_resumed() {
        let f = Fixture::new(READS_A_FILE);
        std::fs::write(f.dir.join("outils/known"), "").unwrap();
        f.turn("Quel est le mot ?").await;
        let args = f.log("args.log");
        let lines: Vec<&str> = args.trim().lines().collect();
        assert_eq!(lines.len(), 2, "{args}");
        assert!(lines[0].contains("--session-id") && lines[1].contains("--resume"), "{args}");
        assert!(f.seen().contains(&"text Le mot est pamplemousse.".to_string()), "{:?}", f.seen());
        assert_eq!(f.seen().iter().filter(|e| e.starts_with("Error")).count(), 0, "{:?}", f.seen());
    }

    /// Arrêter le tour interrompt le CLI, qui ne reste pas en route.
    #[tokio::test]
    async fn stopping_the_turn_interrupts_the_cli() {
        // Après l'ouverture, ce CLI attend sans répondre, et son sous-processus lui survit.
        let f = Fixture::new("hear\nsleep 30\n");
        let ctx = f.ctx();
        let cancel = ctx.cancel.clone();
        let events = f.events.clone();
        tokio::spawn(async move {
            while events.lock().unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            cancel.cancel();
        });
        let started = std::time::Instant::now();
        run_turn(ctx, f.agent.clone(), "Travaille".into()).await;
        assert!(started.elapsed() < Duration::from_secs(20), "le CLI n'a pas été arrêté");
        let seen = f.seen();
        assert!(seen.iter().any(|e| e.contains("Interrompu.")), "{seen:?}");
        assert!(f.log("input.log").contains(r#""subtype":"interrupt""#), "{}", f.log("input.log"));
    }

    /// Le vrai Claude Code, sur l'abonnement de l'utilisateur (un message très court) :
    /// `cargo test real_claude_code -- --ignored --nocapture`. Sans connexion au compte, le tour
    /// doit dire comment se connecter.
    #[tokio::test]
    #[ignore]
    async fn real_claude_code_answers_in_the_thread() {
        let f = Fixture::real();
        f.turn("Réponds seulement : ok").await;
        let seen = f.seen();
        println!("{seen:#?}");
        let logged_out = seen.iter().any(|e| e.contains("n'est pas connecté"));
        let answered = seen.iter().any(|e| e.starts_with("text ")) && !seen.iter().any(|e| e.starts_with("Error"));
        assert!(logged_out || answered, "{seen:?}");
        assert!(f.state.store.memory(&f.session, "faux").unwrap().conversation.is_some());
    }

    /// Le vrai Claude Code prend une conversation menée par le modèle local : ce qu'il sait de la
    /// suite ne peut venir que du compte rendu joint à son message (un message court) :
    /// `cargo test real_claude_code_takes_over -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn real_claude_code_takes_over_a_local_conversation() {
        let f = Fixture::real();
        let store = &f.state.store;
        f.local_turn("Choisis un mot et note-le dans un fichier.", "Je choisis le mot pamplemousse.", "mot.txt", "pamplemousse\n");
        f.turn("Sans lire aucun fichier : quel mot a été choisi avant toi, et dans quel fichier ? Une seule ligne.").await;
        let seen = f.seen();
        println!("{seen:#?}");
        let stored = store.all_messages(&f.session).unwrap();
        let answer = stored.last().unwrap().message.content.to_lowercase();
        println!("réponse : {answer}");
        assert!(!seen.iter().any(|e| e.starts_with("Error")), "{seen:?}");
        assert!(seen.iter().any(|e| e.contains("compte rendu") && e.contains("(3 messages)")), "{seen:?}");
        assert!(!seen.iter().any(|e| e.starts_with("call ")), "il a lu un fichier au lieu du compte rendu : {seen:?}");
        assert!(answer.contains("pamplemousse") && answer.contains("mot.txt"), "{answer}");
    }

    /// Le vrai Claude Code demande avant d'écrire, et écrit une fois autorisé (un message court) :
    /// `cargo test real_claude_code_asks -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn real_claude_code_asks_before_writing() {
        let f = Fixture::real();
        let answered = f.answer(Verdict::Allow);
        f.turn("Crée le fichier note.txt qui contient seulement : ok. Puis réponds seulement : fait.").await;
        let seen = f.seen();
        println!("{seen:#?}");
        answered.abort();
        assert!(seen.iter().any(|e| e.contains("PermissionRequest") && e.contains("Écrire note.txt")), "{seen:?}");
        assert!(seen.iter().any(|e| e.starts_with("call write_file")), "{seen:?}");
        // Le modèle écrit « ok » ou « ok. » selon sa lecture de la consigne.
        assert!(std::fs::read_to_string(f.dir.join("note.txt")).unwrap().starts_with("ok"));
        let roles: Vec<String> = f.state.store.all_messages(&f.session).unwrap().iter().map(|m| m.message.role.clone()).collect();
        println!("{roles:?}");
        assert!(roles.contains(&"tool".to_string()) && roles.last().is_some_and(|r| r == "assistant"), "{roles:?}");
    }

    /// Un CLI qui s'arrête sans rien dire : l'erreur montre ce qu'il a écrit.
    #[tokio::test]
    async fn a_cli_that_dies_shows_what_it_said() {
        let f = Fixture::new("echo 'plus de place sur le disque' >&2\nexit 3\n");
        f.turn("Travaille").await;
        let seen = f.seen();
        assert!(seen.iter().any(|e| e.contains("arrêté sans répondre") && e.contains("plus de place sur le disque")), "{seen:?}");
    }
}
