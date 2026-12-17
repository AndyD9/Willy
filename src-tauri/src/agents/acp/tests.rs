use super::*;

fn kind(event: &AgentEvent) -> String {
    match event {
        AgentEvent::TextDelta { text } => format!("text {text}"),
        AgentEvent::ReasoningDelta { text } => format!("reasoning {text}"),
        AgentEvent::AssistantEnd => "end".into(),
        AgentEvent::ToolCall { name, arguments, .. } => format!("call {name} {arguments}"),
        AgentEvent::ToolResult { content, is_error, .. } => format!("result {is_error} {content}"),
        AgentEvent::Notice { message } => format!("notice {message}"),
        AgentEvent::Error { message } => format!("Error {message}"),
        AgentEvent::UserMessage { text, .. } => format!("user {text}"),
        other => format!("{other:?}"),
    }
}

fn shown(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .flat_map(|s| match s {
            Step::Keep(pictures) => vec![format!("keep {}", pictures.len())],
            Step::Emit(event) => vec![kind(event)],
            Step::Store(m, event) => {
                let calls: String = m.tool_calls.iter().map(|c| format!("[{}]", c.name)).collect();
                vec![format!("store {} {}{calls}", m.role, m.content), kind(event)]
            }
            Step::Plan(items) => vec![format!("plan {}", items.iter().map(|i| format!("{}:{}", i.content, i.status)).collect::<Vec<_>>().join(","))],
        })
        .collect()
}

/// La réponse arrive par morceaux ; elle est enregistrée entière quand un outil ou la fin du
/// tour la ferme.
#[test]
fn a_reply_is_shown_as_it_comes_and_stored_once() {
    let mut t = Translator::new(Path::new("/projet"));
    let mut steps = vec![];
    steps.extend(t.update(&json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "Je réfléchis."}})));
    steps.extend(t.update(&json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Bon"}})));
    steps.extend(t.update(&json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "jour."}})));
    steps.extend(t.update(&json!({"sessionUpdate": "available_commands_update", "availableCommands": []})));
    steps.extend(t.finish());
    assert_eq!(shown(&steps), ["reasoning Je réfléchis.", "text Bon", "text jour.", "store assistant Bonjour.", "end"]);
    assert!(t.finish().is_empty(), "rien à fermer deux fois");
}

/// Les outils de l'agent prennent les noms et les arguments des cartes de Willy, d'après leur genre.
#[test]
fn tools_take_willy_names_and_relative_paths() {
    let roots = [PathBuf::from("/projet")];
    let tool = |call: Value| {
        let (name, args) = describe_tool(&roots, &call);
        format!("{name} {args}")
    };
    assert_eq!(tool(json!({"kind": "read", "title": "Lire", "locations": [{"path": "/projet/src/a.rs"}]})), r#"read_file {"path":"src/a.rs"}"#);
    assert_eq!(
        tool(json!({"kind": "edit", "content": [{"type": "diff", "path": "/projet/a.rs", "oldText": "un", "newText": "deux"}]})),
        r#"edit_file {"path":"a.rs","old_string":"un","new_string":"deux"}"#
    );
    assert_eq!(
        tool(json!({"kind": "edit", "content": [{"type": "diff", "path": "/projet/b.rs", "oldText": null, "newText": "neuf"}]})),
        r#"write_file {"path":"b.rs","content":"neuf"}"#
    );
    assert_eq!(tool(json!({"kind": "execute", "title": "cargo test", "rawInput": {"command": "cargo test -q"}})), r#"bash {"command":"cargo test -q"}"#);
    assert_eq!(tool(json!({"kind": "execute", "title": "cargo test"})), r#"bash {"command":"cargo test"}"#);
    assert_eq!(tool(json!({"kind": "search", "title": "TODO", "rawInput": {"pattern": "TODO"}})), r#"grep {"pattern":"TODO"}"#);
    assert_eq!(tool(json!({"kind": "other", "title": "Save memory", "rawInput": {"fact": "x"}})), r#"save {"fact":"x"}"#);
    assert_eq!(tool(json!({"title": ""})), r#"tool {"title":""}"#);
}

/// Une demande qui touche plusieurs fichiers le dit, et ne passe pas pour une modification ordinaire.
#[test]
fn an_edit_of_several_files_says_so() {
    let diff = |path: &str| json!({"type": "diff", "path": path, "oldText": "un", "newText": "deux"});
    let one = json!({"toolCallId": "t1", "kind": "edit", "content": [diff("/projet/a.rs")]});
    let two = json!({"toolCallId": "t2", "kind": "edit", "content": [diff("/projet/a.rs"), diff("/ailleurs/b.rs")]});
    assert_eq!((written_file(&one), written_file(&two)), (Some("/projet/a.rs"), None));
    assert_eq!(Translator::new(Path::new("/projet")).asked(&two).2, "Modifier a.rs et un autre fichier");
}

/// Un outil est annoncé une fois, d'où que vienne sa première mention, et rend un résultat ; un
/// outil resté sans résultat à la fin du tour en reçoit un.
#[test]
fn a_tool_is_announced_once_and_always_gets_a_result() {
    let mut t = Translator::new(Path::new("/projet"));
    let call = json!({"toolCallId": "t1", "kind": "read", "title": "Lire a.rs", "status": "pending", "locations": [{"path": "/projet/a.rs"}]});
    // La demande d'autorisation arrive avant l'annonce.
    let (steps, tool, _, _) = t.asked(&call);
    assert_eq!(tool, "read_file");
    assert_eq!(shown(&steps), ["store assistant [read_file]", r#"call read_file {"path":"a.rs"}"#]);
    let mut announce = call.clone();
    announce["sessionUpdate"] = json!("tool_call");
    assert!(t.update(&announce).is_empty());
    let done = json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed", "content": [{"type": "content", "content": {"type": "text", "text": "fn main() {}"}}]});
    assert_eq!(shown(&t.update(&done)), ["store tool fn main() {}", "result false fn main() {}"]);
    assert!(t.update(&done).is_empty(), "un seul résultat");
    // Un outil connu par sa seule mise à jour, puis jamais terminé.
    let late = json!({"sessionUpdate": "tool_call_update", "toolCallId": "t2", "kind": "execute", "title": "sleep 100", "status": "in_progress"});
    assert_eq!(shown(&t.update(&late)), ["store assistant [bash]", r#"call bash {"command":"sleep 100"}"#]);
    assert_eq!(shown(&t.finish()), ["store tool interrompu", "result true interrompu"]);
}

#[test]
fn the_plan_and_the_permission_options() {
    let mut t = Translator::new(Path::new("/projet"));
    let plan = json!({"sessionUpdate": "plan", "entries": [{"content": "Lire", "status": "completed", "priority": "high"}, {"content": "Écrire"}]});
    assert_eq!(shown(&t.update(&plan)), ["plan Lire:completed,Écrire:pending"]);
    let options = json!([
        {"optionId": "toujours", "kind": "allow_always"},
        {"optionId": "oui", "kind": "allow_once"},
        {"optionId": "non", "kind": "reject_once"},
    ]);
    assert_eq!(option_for(&options, true).as_deref(), Some("oui"));
    assert_eq!(option_for(&options, false).as_deref(), Some("non"));
    // Faute de l'option exacte, la plus proche dans le même sens ; jamais l'inverse.
    let only_always = json!([{"optionId": "toujours", "kind": "allow_always"}]);
    assert_eq!(option_for(&only_always, true).as_deref(), Some("toujours"));
    assert_eq!(option_for(&only_always, false), None);
    assert_eq!((mode_for("manual"), mode_for("auto"), mode_for("full"), mode_for("yolo")), ("default", "autoEdit", "yolo", "yolo"));
}

// ---------- processus, avec un faux agent ACP ----------

#[cfg(unix)]
mod process {
    use super::*;
    use crate::state::{AppState, Verdict};
    use crate::store::Store;
    use tokio_util::sync::CancellationToken;

    /// Un faux agent ACP en shell. Il note ce qu'il reçoit (`heard.log`) et chaque lancement
    /// (`starts.log`), se souvient des conversations ouvertes (`known`), et joue à chaque demande
    /// le scénario du fichier `prompt.sh` (qui dispose de `$id`, `say` et `hear`).
    const AGENT: &str = r#"#!/bin/sh
here="$(dirname "$0")"
echo start >> "$here/starts.log"
say() { printf '%s\n' "$1"; }
hear() { IFS= read -r line || exit 0; printf '%s\n' "$line" >> "$here/heard.log"; }
update() { say '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":'"$1"'}}'; }
while hear; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) say '{"jsonrpc":"2.0","id":'$id',"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":true}}}' ;;
    *'"method":"session/new"'*)
      touch "$here/known"
      say '{"jsonrpc":"2.0","id":'$id',"result":{"sessionId":"s1","modes":{"availableModes":[{"id":"default"},{"id":"autoEdit"},{"id":"yolo"}],"currentModeId":"default"}}}' ;;
    *'"method":"session/load"'*)
      if [ -f "$here/known" ]; then
        update '{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"ancienne réponse rejouée"}}'
        say '{"jsonrpc":"2.0","id":'$id',"result":{}}'
      else
        say '{"jsonrpc":"2.0","id":'$id',"error":{"code":-32603,"message":"Internal error","data":{"details":"Session not found"}}}'
      fi ;;
    *'"method":"session/set_mode"'*) say '{"jsonrpc":"2.0","id":'$id',"result":{}}' ;;
    *'"method":"session/prompt"'*) . "$here/prompt.sh" ;;
  esac
done
"#;

    const READS: &str = r#"
update '{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"Voyons."}}'
update '{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Je lis."}}'
update '{"sessionUpdate":"tool_call","toolCallId":"t1","kind":"read","title":"Lire notes.txt","status":"pending","locations":[{"path":"'"$PWD"'/notes.txt"}]}'
update '{"sessionUpdate":"tool_call_update","toolCallId":"t1","status":"completed","content":[{"type":"content","content":{"type":"text","text":"pamplemousse"}}]}'
update '{"sessionUpdate":"plan","entries":[{"content":"Lire","status":"completed"}]}'
update '{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Le mot est pamplemousse."}}'
say '{"jsonrpc":"2.0","id":'$id',"result":{"stopReason":"end_turn"}}'
"#;

    /// Demande l'accord avant d'écrire, puis écrit ou renonce selon la réponse.
    const WRITES: &str = r#"
say '{"jsonrpc":"2.0","id":900,"method":"session/request_permission","params":{"sessionId":"s1","toolCall":{"toolCallId":"w1","kind":"edit","title":"Écrire","status":"pending","content":[{"type":"diff","path":"'"$PWD"'/neuf.txt","oldText":null,"newText":"bonjour"}]},"options":[{"optionId":"oui","kind":"allow_once"},{"optionId":"non","kind":"reject_once"}]}}'
say '{"jsonrpc":"2.0","id":901,"method":"fs/read_text_file","params":{"path":"x"}}'
hear
answer="$line"
hear
case "$answer" in
  *'"optionId":"oui"'*) echo bonjour > neuf.txt; update '{"sessionUpdate":"tool_call_update","toolCallId":"w1","status":"completed"}' ;;
  *) update '{"sessionUpdate":"tool_call_update","toolCallId":"w1","status":"failed"}' ;;
esac
say '{"jsonrpc":"2.0","id":'$id',"result":{"stopReason":"end_turn"}}'
"#;

    /// Commence une commande et attend qu'on l'arrête.
    const WAITS: &str = r#"
update '{"sessionUpdate":"tool_call","toolCallId":"c1","kind":"execute","title":"sleep 100","status":"in_progress"}'
hear
say '{"jsonrpc":"2.0","id":'$id',"result":{"stopReason":"cancelled"}}'
"#;

    struct Fixture {
        dir: PathBuf,
        state: Arc<AppState>,
        agent: ExternalAgent,
        session: String,
        events: Arc<Mutex<Vec<EventEnvelope>>>,
    }

    impl Fixture {
        fn new(prompt: &str) -> Self {
            use std::os::unix::fs::PermissionsExt;
            let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
            let tools = dir.join("outils");
            std::fs::create_dir_all(&tools).unwrap();
            let cli = tools.join("faux-acp");
            std::fs::write(&cli, AGENT).unwrap();
            std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
            let agent = ExternalAgent {
                id: "faux".into(),
                name: "Faux ACP".into(),
                command: cli.to_string_lossy().into(),
                chat: ACP.into(),
                chat_args: vec!["--acp".into()],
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
            let f = Fixture { dir, state: Arc::new(AppState::new(store, std::env::temp_dir())), agent, session: session.id, events: Arc::default() };
            f.plays(prompt);
            f
        }

        /// Le scénario joué à la prochaine demande.
        fn plays(&self, prompt: &str) {
            std::fs::write(self.dir.join("outils/prompt.sh"), prompt).unwrap();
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

        /// Les demandes reçues par l'agent, dans l'ordre : leur méthode.
        fn methods(&self) -> Vec<String> {
            self.log("heard.log")
                .lines()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .filter_map(|m| m["method"].as_str().map(String::from))
                .collect()
        }

        /// Le texte de la dernière demande reçue.
        fn last_prompt(&self) -> String {
            let heard = self.log("heard.log");
            let prompts: Vec<Value> =
                heard.lines().filter_map(|l| serde_json::from_str(l).ok()).filter(|m: &Value| m["method"] == "session/prompt").collect();
            prompts.last().unwrap()["params"]["prompt"][0]["text"].as_str().unwrap().to_string()
        }

        fn stored(&self) -> Vec<String> {
            let all = self.state.store.all_messages(&self.session).unwrap();
            assert!(all.iter().all(|m| m.message.bot.as_deref() == (m.message.role != "user").then_some("faux")), "chaque réponse porte son auteur");
            all.iter()
                .map(|m| format!("{} {}{}", m.message.role, m.message.content, m.message.tool_calls.first().map_or(String::new(), |c| format!("[{}]", c.name))))
                .collect()
        }

        /// Répond à la prochaine demande d'autorisation, comme le ferait l'utilisateur.
        fn answer(&self, verdict: Verdict) -> tokio::task::JoinHandle<()> {
            let state = self.state.clone();
            tokio::spawn(async move {
                loop {
                    let asked = state.pending.lock().unwrap().drain().next();
                    if let Some((_, tx)) = asked {
                        let _ = tx.send(crate::state::Decision::from_user(verdict));
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            self.state.acp.close(&self.session, None);
            std::fs::remove_dir_all(&self.dir).ok();
        }
    }

    /// Un tour : la réflexion, le texte, l'outil et son résultat, le plan, dans le fil et dans
    /// la base ; l'agent reste ouvert pour le tour suivant.
    #[tokio::test]
    async fn a_turn_shows_the_agent_answer_and_keeps_it_open() {
        let f = Fixture::new(READS);
        f.turn("Quel est le mot ?").await;
        let seen = f.seen();
        let expected = [
            "user Quel est le mot ?",
            "reasoning Voyons.",
            "text Je lis.",
            "end",
            r#"call read_file {"path":"notes.txt"}"#,
            "result false pamplemousse",
            "text Le mot est pamplemousse.",
            "end",
        ];
        let got: Vec<&String> = seen.iter().filter(|e| !e.starts_with("Plan") && !e.starts_with("Turn")).collect();
        assert_eq!(got, expected, "{seen:#?}");
        assert!(seen.iter().any(|e| e.starts_with("Plan")), "{seen:?}");
        assert_eq!(
            f.stored(),
            ["user Quel est le mot ?", "assistant Je lis.", "assistant [read_file]", "tool pamplemousse", "assistant Le mot est pamplemousse."]
        );
        assert_eq!(f.state.store.plan(&f.session).unwrap()[0].content, "Lire");
        assert_eq!(f.methods(), ["initialize", "session/new", "session/prompt"]);
        // Le protocole n'a pas de place pour des consignes : elles ouvrent la conversation, une fois.
        let heard = f.last_prompt();
        assert!(heard.starts_with("[Willy] In this conversation you are Faux ACP") && heard.ends_with("\n\nQuel est le mot ?"), "{heard}");

        // Tour suivant : le même processus, la même conversation.
        f.turn("Encore.").await;
        assert_eq!(f.log("starts.log").lines().count(), 1);
        assert_eq!(f.methods()[3..], ["session/prompt"]);
        assert_eq!(f.last_prompt(), "Encore.");
    }

    /// Après un redémarrage de Willy, l'agent recharge sa conversation : pas de compte rendu, et
    /// ce qu'il rejoue n'est pas pris pour une réponse. S'il l'a perdue, il en ouvre une
    /// nouvelle et reçoit le compte rendu de toute la conversation.
    #[tokio::test]
    async fn the_agent_reloads_its_conversation_or_is_told_everything() {
        let f = Fixture::new(READS);
        f.turn("Quel est le mot ?").await;
        f.state.acp.close(&f.session, None);
        f.events.lock().unwrap().clear();
        f.turn("Encore.").await;
        assert_eq!(f.methods()[3..], ["initialize", "session/load", "session/prompt"]);
        assert_eq!(f.last_prompt(), "Encore.");
        assert!(!f.seen().iter().any(|e| e.contains("rejouée") || e.starts_with("notice")), "{:?}", f.seen());

        // L'agent a oublié la conversation.
        f.state.acp.close(&f.session, None);
        std::fs::remove_file(f.dir.join("outils/known")).unwrap();
        f.turn("Et maintenant ?").await;
        assert_eq!(f.methods()[6..], ["initialize", "session/load", "session/new", "session/prompt"]);
        let heard = f.last_prompt();
        assert!(heard.contains("[Willy] You are joining a conversation"), "{heard}");
        assert!(heard.contains("User: Quel est le mot ?") && heard.contains("→ read_file notes.txt"), "{heard}");
        assert!(heard.ends_with("The user's message:\n\nEt maintenant ?"), "{heard}");
    }

    /// Sans clavier, l'agent reste dans un mode où il demande, et chaque demande est refusée sans
    /// déranger l'utilisateur. Un agent qui n'a pas ce mode ne répond pas.
    #[tokio::test]
    async fn without_the_keyboard_the_agent_writes_nothing() {
        let f = Fixture::new(WRITES);
        f.state.store.set_session_mode(&f.session, "full").unwrap();
        run_turn(Ctx { writes: false, ..f.ctx() }, f.agent.clone(), "Écris neuf.txt".into()).await;
        let seen = f.seen();
        assert!(!seen.iter().any(|e| e.contains("PermissionRequest")), "{seen:#?}");
        assert!(seen.iter().any(|e| e == "result true échec"), "{seen:#?}");
        assert!(!f.dir.join("neuf.txt").exists());
        assert!(!f.log("heard.log").contains("yolo"), "{}", f.log("heard.log"));

        let cli = f.dir.join("outils/faux-acp");
        let blind = std::fs::read_to_string(&cli).unwrap().replace(r#""id":"default""#, r#""id":"libre""#);
        std::fs::write(&cli, blind).unwrap();
        f.state.acp.close(&f.session, None);
        std::fs::remove_file(f.dir.join("outils/known")).unwrap();
        run_turn(Ctx { writes: false, ..f.ctx() }, f.agent.clone(), "Encore".into()).await;
        assert!(f.seen().iter().any(|e| e.contains("donne-lui le clavier")), "{:#?}", f.seen());
    }

    /// L'agent demande s'il peut écrire : la question est posée dans le fil, la réponse lui est
    /// rendue avec l'option qu'il proposait ; ce que Willy ne sait pas faire est refusé sans le
    /// laisser attendre. Le mode de la session lui est donné.
    #[tokio::test]
    async fn the_user_answers_the_agent_permission_requests() {
        let f = Fixture::new(WRITES);
        f.state.store.set_session_mode(&f.session, "auto").unwrap();
        let answered = f.answer(Verdict::Allow);
        f.turn("Écris neuf.txt").await;
        answered.await.unwrap();
        let seen = f.seen();
        assert_eq!(seen[2], r#"call write_file {"path":"neuf.txt","content":"bonjour"}"#, "{seen:#?}");
        assert!(seen.iter().any(|e| e.contains("PermissionRequest") && e.contains("Écrire neuf.txt")), "{seen:#?}");
        assert!(seen.iter().any(|e| e == "result false ok"), "{seen:#?}");
        assert_eq!(std::fs::read_to_string(f.dir.join("neuf.txt")).unwrap(), "bonjour\n");
        let heard = f.log("heard.log");
        assert!(heard.contains(r#""modeId":"autoEdit""#), "{heard}");
        assert!(heard.contains(r#""id":901"#) && heard.contains("-32601"), "{heard}");
        assert!(heard.contains(r#""outcome":"selected""#) && heard.contains(r#""optionId":"oui""#), "{heard}");

        // Refus : l'agent le sait, et rien n'est écrit.
        std::fs::remove_file(f.dir.join("neuf.txt")).unwrap();
        f.events.lock().unwrap().clear();
        let answered = f.answer(Verdict::Deny);
        f.turn("Encore").await;
        answered.await.unwrap();
        assert!(f.log("heard.log").contains(r#""optionId":"non""#));
        assert!(f.seen().iter().any(|e| e == "result true échec"), "{:?}", f.seen());
        assert!(!f.dir.join("neuf.txt").exists());
    }

    /// Arrêter le tour le dit à l'agent ; l'outil en cours reçoit un résultat, et l'agent reste
    /// ouvert pour la suite.
    #[tokio::test]
    async fn stopping_the_turn_tells_the_agent() {
        let f = Fixture::new(WAITS);
        let ctx = f.ctx();
        let cancel = ctx.cancel.clone();
        let turn = tokio::spawn(run_turn(ctx, f.agent.clone(), "Attends".into()));
        while !f.seen().iter().any(|e| e.starts_with("call bash")) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let begun = std::time::Instant::now();
        cancel.cancel();
        turn.await.unwrap();
        assert!(begun.elapsed() < STOP_GRACE, "l'agent a conclu de lui-même");
        assert_eq!(f.methods().last().map(String::as_str), Some("session/cancel"));
        assert!(f.seen().iter().any(|e| e == "result true interrompu"), "{:?}", f.seen());
        assert_eq!(f.stored(), ["user Attends", "assistant [bash]", "tool interrompu"]);
        f.plays(READS);
        f.turn("Reprends").await;
        assert_eq!(f.log("starts.log").lines().count(), 1);
    }

    /// Le vrai Gemini CLI, sur le compte de l'utilisateur (un message court, petit modèle) :
    /// `cargo test real_gemini -- --ignored --nocapture`. Montre la forme réelle de ses
    /// notifications, appel d'outil compris.
    #[tokio::test]
    #[ignore]
    async fn real_gemini_answers_in_the_thread() {
        let mut f = Fixture::new("");
        f.agent.command = "gemini".into();
        f.agent.chat_args = ["--acp", "-m", "gemini-2.5-flash"].map(String::from).to_vec();
        std::fs::write(f.dir.join("mot.txt"), "pamplemousse\n").unwrap();
        f.turn("Lis le fichier mot.txt et réponds seulement par le mot qu'il contient.").await;
        let seen = f.seen();
        println!("{seen:#?}");
        assert!(!seen.iter().any(|e| e.starts_with("Error")), "{seen:?}");
        assert!(seen.iter().any(|e| e.starts_with("call read_file")), "{seen:?}");
        let stored = f.state.store.all_messages(&f.session).unwrap();
        assert!(stored.last().unwrap().message.content.to_lowercase().contains("pamplemousse"));
    }

    /// Un agent qui meurt en plein tour : le fil dit ce qu'il a écrit, et le suivant le relance.
    #[tokio::test]
    async fn an_agent_that_dies_is_reported_and_restarted() {
        let f = Fixture::new("echo 'plus de quota' >&2\nexit 3\n");
        f.turn("Bonjour").await;
        let seen = f.seen();
        assert!(seen.iter().any(|e| e.starts_with("Error Faux ACP s'est arrêté.") && e.contains("plus de quota")), "{seen:#?}");
        f.plays(READS);
        f.turn("Encore").await;
        assert_eq!(f.log("starts.log").lines().count(), 2);
        assert!(f.seen().iter().any(|e| e == "text Le mot est pamplemousse."));
    }
}

/// Une capture renvoyée par un outil : gardée d'abord, puis citée par le résultat affiché et enregistré.
#[test]
fn a_picture_in_a_tool_result_is_kept_for_the_transcript() {
    let mut t = Translator::new(Path::new("/projet"));
    t.update(&json!({"sessionUpdate": "tool_call", "toolCallId": "t1", "title": "Capture", "kind": "other"}));
    let done = json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed", "content": [{"type": "content", "content": {"type": "image", "mimeType": "image/png", "data": crate::images::PIXEL}}]});
    let steps = t.update(&done);
    assert_eq!(shown(&steps)[0], "keep 1");
    let Step::Keep(pictures) = &steps[0] else { panic!() };
    let Step::Store(stored, AgentEvent::ToolResult { images, .. }) = &steps[1] else { panic!() };
    assert_eq!(images, &[pictures[0].name.clone()]);
    assert_eq!(&stored.images, images);
}
