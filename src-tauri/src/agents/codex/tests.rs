use super::*;

fn changes(list: Value) -> Value {
    json!({ "type": "fileChange", "id": "f1", "status": "inProgress", "changes": list })
}

/// Le shell qui lance une commande n'est pas montré ; une commande qu'on ne sait pas déballer sans
/// risque de la déformer l'est telle quelle.
#[test]
fn the_shell_around_a_command_is_hidden() {
    assert_eq!(unwrapped("/bin/zsh -lc 'cat mot.txt'"), "cat mot.txt");
    assert_eq!(unwrapped(r#"/bin/zsh -lc "printf 'x' > \"a b\" && echo \$HOME""#), r#"printf 'x' > "a b" && echo $HOME"#);
    assert_eq!(unwrapped("bash -c 'ls'"), "ls");
    for kept in ["ls -la", r"/bin/zsh -lc 'echo '\''oui'\'''", r#"zsh -lc "a" "b""#, "git -c x=y log", "sudo sh -c 'rm a'"] {
        assert_eq!(unwrapped(kept), kept);
    }
}

#[test]
fn commands_that_read_take_the_reading_cards() {
    let roots = [PathBuf::from("/projet")];
    let card = |actions: Value| {
        let (name, args) = describe_command(&roots, &json!({ "command": "/bin/zsh -lc 'x'", "commandActions": actions }));
        format!("{name} {args}")
    };
    assert_eq!(card(json!([{"type": "read", "path": "/projet/src/a.rs"}])), r#"read_file {"path":"src/a.rs"}"#);
    assert_eq!(card(json!([{"type": "listFiles", "path": null}])), r#"list_dir {"path":"."}"#);
    assert_eq!(card(json!([{"type": "search", "query": "TODO", "path": "/projet/src"}])), r#"grep {"pattern":"TODO","path":"src"}"#);
    assert_eq!(card(json!([{"type": "search", "query": null}])), r#"bash {"command":"x"}"#);
    assert_eq!(card(json!([{"type": "read", "path": "a"}, {"type": "unknown"}])), r#"bash {"command":"x"}"#);
}

/// Un diff unifié redevient un avant et un après, que la carte de Willy sait montrer.
#[test]
fn a_diff_gives_both_sides() {
    let (old, new) = sides("--- a\n+++ b\n@@ -1,2 +1,2 @@\n garde\n--- tiret\n+é neuf\n@@ -9 +9 @@\n-fin\n+FIN\n\\ No newline at end of file\n");
    assert_eq!((old.as_str(), new.as_str()), ("garde\n-- tiret\n…\nfin\n", "garde\né neuf\n…\nFIN\n"));
}

/// Le modèle réglé dans Codex ne sert que si le compte le propose.
#[test]
fn the_model_is_one_the_account_offers() {
    let offered = json!({ "data": [{ "id": "petit", "model": "petit" }, { "id": "luna", "model": "luna", "isDefault": true }] });
    assert_eq!(model_for("petit", &offered), "petit");
    assert_eq!(model_for("grand", &offered), "luna");
    assert_eq!(model_for("grand", &Value::Null), "grand", "sans liste, on ne change rien");
}

/// Sans clavier : ni écriture, ni connecteur, ni accord possible, quel que soit le mode de la session.
#[test]
fn without_the_keyboard_codex_only_reads() {
    for mode in ["manual", "auto", "full", "yolo"] {
        assert_eq!(policy(false, mode), ("never", "readOnly"));
    }
    assert_eq!((policy(true, "manual"), policy(true, "auto")), (("untrusted", "workspaceWrite"), ("untrusted", "workspaceWrite")));
    assert_eq!(policy(true, "yolo"), ("never", "dangerFullAccess"));
    let servers = json!({ "figma": {}, app_id::MCP_NAME: {} });
    let cut = overrides(false, &servers, None);
    assert_eq!((&cut["mcp_servers"]["figma"]["enabled"], &cut["features"]["plugins"]), (&json!(false), &json!(false)));
    let kept = overrides(true, &servers, None);
    assert_eq!(kept["mcp_servers"], json!({ app_id::MCP_NAME: { "enabled": false } }), "Willy ne se pilote pas lui-même");
    assert!(kept["features"].is_null());
    // Dans un salon, il a de quoi proposer une session ; le jeton est dans son environnement.
    let seat = Seat { url: "http://127.0.0.1:1/mcp".into(), token: "secret".into() };
    let room = overrides(false, &servers, Some(&seat));
    let salon = &room["mcp_servers"][desk::SERVER];
    assert_eq!(salon["bearer_token_env_var"], desk::TOKEN_VAR);
    assert_eq!(salon["omit_tools_from"], json!(["deferred", "code_mode"]), "le modèle voit l'outil d'emblée");
    assert!(room["mcp_servers"]["figma"]["enabled"] == false && !room.to_string().contains("secret"));
    assert_eq!(mcp_name(&json!({ "server": desk::SERVER, "tool": crate::room::PROPOSE })), crate::room::PROPOSE);
}

/// Une demande d'accord montre chaque fichier touché, et rien n'est demandé sur ce qu'on ne peut montrer.
#[test]
fn an_approval_shows_every_file() {
    let mut t = Translator::new(Path::new("/projet"), "t1", "Codex");
    let two = changes(json!([
        { "path": "/projet/a.txt", "kind": { "type": "add" }, "diff": "un\n" },
        { "path": "/projet/b.txt", "kind": { "type": "update", "move_path": "/ailleurs/c.txt" }, "diff": "@@ -1 +1 @@\n-x\n+y\n" },
    ]));
    t.read("item/started", &json!({ "threadId": "t1", "item": two }));
    let asked = change_question(&t, &json!({ "itemId": "f1" })).unwrap();
    assert_eq!(asked.title, "Modifier 2 fichiers");
    assert!(asked.detail.contains("Écrire a.txt\nun") && asked.detail.contains("Déplacer b.txt vers /ailleurs/c.txt\n@@"), "{}", asked.detail);
    assert_eq!(asked.files, ["/projet/a.txt", "/projet/b.txt", "/ailleurs/c.txt"].map(PathBuf::from));
    assert!(change_question(&t, &json!({ "itemId": "inconnu" })).is_none());

    let params = json!({ "itemId": "c9", "command": "/bin/zsh -lc 'npm i'", "cwd": "/ailleurs", "reason": "réseau" });
    let asked = command_question(&t, &params);
    assert_eq!((asked.tool.as_str(), asked.detail.as_str(), asked.call), ("bash", "npm i\n\nDossier : /ailleurs\n\nRaison donnée : réseau", None));
}

#[test]
fn a_failed_turn_says_what_to_do() {
    let codex = ExternalAgent { name: "Codex".into(), command: "codex".into(), ..Default::default() };
    let said = |info: &str| failure(&codex, &json!({ "message": "why", "codexErrorInfo": info }), Some("grand"), &["luna".into()]);
    assert!(said("modelNotFound").contains("« grand »") && said("modelNotFound").ends_with("Ton compte propose : luna."));
    assert!(said("unauthorized").contains("`codex login`"));
    assert!(said("usageLimitExceeded").contains("limite de ton abonnement"));
    assert_eq!(said("other"), "Codex s'est arrêté sur une erreur : why");
}

// ---------- processus, avec un faux Codex ----------

#[cfg(unix)]
mod process {
    use super::*;
    use crate::agents::fake::Fixture;
    use crate::agents::shown::shown;
    use crate::state::Verdict;
    use std::time::Duration;

    /// Un faux `codex app-server` en shell, d'après des échanges relevés sur le vrai (0.177). Il note ce
    /// qu'il reçoit (`heard.log`) et chaque lancement (`starts.log`), se souvient de sa conversation
    /// (`known`), et joue à chaque tour le scénario de `prompt.sh` (`$id`, `say`, `hear`, `note`, `item`).
    const AGENT: &str = r#"#!/bin/sh
here="$(dirname "$0")"
echo start >> "$here/starts.log"
say() { printf '%s\n' "$1"; }
hear() { IFS= read -r line || exit 0; printf '%s\n' "$line" >> "$here/heard.log"; }
note() { say '{"method":"'"$1"'","params":{"threadId":"t1","turnId":"u1",'"$2"'}}'; }
item() { note "item/$1" '"item":'"$2"; }
ends() { note turn/completed '"turn":{"id":"u1","items":[],"status":"'"$1"'","error":'"${2:-null}"'}'; }
while hear; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) say '{"id":'$id',"result":{"userAgent":"faux"}}' ;;
    *'"method":"account/read"'*)
      if [ -f "$here/logged-out" ]; then say '{"id":'$id',"result":{"account":null,"requiresOpenaiAuth":true}}'
      else say '{"id":'$id',"result":{"account":{"type":"chatgpt","planType":"go"},"requiresOpenaiAuth":true}}'; fi ;;
    *'"method":"config/read"'*) say '{"id":'$id',"result":{"config":{"mcp_servers":{"figma":{"url":"x"}}}}}' ;;
    *'"method":"thread/start"'*)
      touch "$here/known"
      say '{"id":'$id',"result":{"thread":{"id":"t1"},"model":"grand"}}' ;;
    *'"method":"thread/resume"'*)
      if [ -f "$here/known" ]; then say '{"id":'$id',"result":{"thread":{"id":"t1"},"model":"luna"}}'
      else say '{"id":'$id',"error":{"code":-32600,"message":"no rollout found"}}'; fi ;;
    *'"method":"model/list"'*) say '{"id":'$id',"result":{"data":[{"id":"luna","model":"luna","hidden":false,"isDefault":true}]}}' ;;
    *'"method":"turn/start"'*)
      say '{"id":'$id',"result":{"turn":{"id":"u1","items":[],"status":"inProgress"}}}'
      . "$here/prompt.sh" ;;
  esac
done
"#;

    const READS: &str = r#"
note item/reasoning/summaryTextDelta '"itemId":"r1","delta":"Voyons.","summaryIndex":0'
say '{"method":"item/agentMessage/delta","params":{"threadId":"autre","turnId":"u9","itemId":"m9","delta":"sous-agent"}}'
note item/agentMessage/delta '"itemId":"m1","delta":"Je "'
note item/agentMessage/delta '"itemId":"m1","delta":"lis."'
item completed '{"type":"agentMessage","id":"m1","text":"Je lis."}'
item started '{"type":"commandExecution","id":"c1","command":"/bin/zsh -lc '"'cat notes.txt'"'","status":"inProgress","commandActions":[{"type":"read","command":"cat notes.txt","name":"notes.txt","path":"'"$PWD"'/notes.txt"}]}'
item completed '{"type":"commandExecution","id":"c1","command":"/bin/zsh -lc '"'cat notes.txt'"'","status":"completed","exitCode":0,"aggregatedOutput":"pamplemousse\n","commandActions":[]}'
note turn/plan/updated '"plan":[{"step":"Lire","status":"completed"},{"step":"Dire","status":"inProgress"}]'
item completed '{"type":"agentMessage","id":"m2","text":"Le mot est pamplemousse."}'
ends completed
"#;

    /// Demande l'accord pour un fichier puis pour une commande, et agit selon la réponse.
    const WRITES: &str = r#"
item started '{"type":"fileChange","id":"f1","status":"inProgress","changes":[{"path":"'"$PWD/${file:-neuf.txt}"'","kind":{"type":"add"},"diff":"bonjour\n"}]}'
say '{"id":0,"method":"item/fileChange/requestApproval","params":{"threadId":"t1","turnId":"u1","itemId":"f1","startedAtMs":1,"reason":null,"grantRoot":null}}'
hear
case "$line" in
  *'"decision":"accept"'*) echo bonjour > "${file:-neuf.txt}"; status=completed ;;
  *) status=declined ;;
esac
item completed '{"type":"fileChange","id":"f1","status":"'$status'","changes":[]}'
say '{"id":1,"method":"item/tool/requestUserInput","params":{"threadId":"t1"}}'
hear
ends completed
"#;

    const RUNS: &str = r#"
item started '{"type":"commandExecution","id":"c1","command":"/bin/zsh -lc '"'touch fait'"'","status":"inProgress","commandActions":[{"type":"unknown","command":"touch fait"}]}'
say '{"id":0,"method":"item/commandExecution/requestApproval","params":{"threadId":"t1","turnId":"u1","itemId":"c1","startedAtMs":1,"command":"/bin/zsh -lc '"'touch fait'"'"}}'
hear
case "$line" in *'"decision":"accept"'*) status=completed ;; *) status=declined ;; esac
item completed '{"type":"commandExecution","id":"c1","command":"x","status":"'$status'","commandActions":[]}'
ends completed
"#;

    fn fixture(prompt: &str) -> Fixture {
        Fixture::new(AGENT, CODEX, &["app-server"], prompt)
    }

    fn last_turn(f: &Fixture) -> Value {
        f.heard("turn/start").last().unwrap()["params"].clone()
    }

    fn asked(f: &Fixture) -> bool {
        f.seen().iter().any(|e| e.contains("PermissionRequest"))
    }

    /// Un tour dans le fil et dans la base, avec un modèle que le compte propose ; Codex reste ouvert, et
    /// ses sous-agents ne parlent pas à sa place.
    #[tokio::test]
    async fn a_turn_shows_codex_answer_and_keeps_it_open() {
        let f = fixture(READS);
        f.turn("Quel est le mot ?").await;
        let seen = f.seen();
        let got: Vec<&String> = seen.iter().filter(|e| !e.starts_with("Plan") && !e.starts_with("Turn")).collect();
        let expected = [
            "user Quel est le mot ?",
            "notice Ton compte ne propose pas grand, le modèle réglé dans Faux CLI : il répond avec luna.",
            "reasoning Voyons.",
            "text Je ",
            "text lis.",
            "end",
            r#"call read_file {"path":"notes.txt"}"#,
            "result false pamplemousse",
            "text Le mot est pamplemousse.",
            "end",
        ];
        assert_eq!(got, expected, "{seen:#?}");
        assert_eq!(
            f.stored(),
            ["user Quel est le mot ?", "assistant Je lis.", "assistant [read_file]", "tool pamplemousse", "assistant Le mot est pamplemousse."]
        );
        let plan = f.state.store.plan(&f.session).unwrap();
        assert_eq!((plan[0].status.as_str(), plan[1].status.as_str()), ("completed", "in_progress"));
        assert_eq!(f.methods(), ["initialize", "initialized", "account/read", "config/read", "thread/start", "model/list", "turn/start"]);
        assert!(f.heard("thread/start")[0]["params"]["developerInstructions"].as_str().unwrap().starts_with("In this conversation you are Faux CLI"));
        let sent = last_turn(&f);
        assert_eq!((&sent["model"], &sent["approvalPolicy"], &sent["sandboxPolicy"]["type"]), (&json!("luna"), &json!("untrusted"), &json!("workspaceWrite")));

        // Tour suivant : le même processus, la même conversation.
        f.turn("Encore.").await;
        assert_eq!(f.log("starts.log").lines().count(), 1);
        assert_eq!(last_turn(&f)["input"][0]["text"], "Encore.");
    }

    /// Après un redémarrage, la conversation est reprise ; perdue, une neuve reçoit tout ce qui s'est dit.
    #[tokio::test]
    async fn codex_resumes_its_conversation_or_is_told_everything() {
        let f = fixture(READS);
        f.turn("Quel est le mot ?").await;
        f.state.connections.close(&f.session, None);
        f.events.lock().unwrap().clear();
        f.turn("Encore.").await;
        assert_eq!(f.heard("thread/resume")[0]["params"]["threadId"], "t1");
        assert_eq!((f.heard("thread/start").len(), last_turn(&f)["input"][0]["text"].as_str()), (1, Some("Encore.")));
        assert!(!f.seen().iter().any(|e| e.starts_with("notice")), "{:?}", f.seen());

        f.state.connections.close(&f.session, None);
        std::fs::remove_file(f.dir.join("outils/known")).unwrap();
        f.turn("Et maintenant ?").await;
        let sent = last_turn(&f);
        let heard = sent["input"][0]["text"].as_str().unwrap();
        assert!(heard.contains("User: Quel est le mot ?") && heard.ends_with("The user's message:\n\nEt maintenant ?"), "{heard}");
    }

    /// En Manuel, chaque modification est demandée, et la réponse de l'utilisateur est respectée.
    #[tokio::test]
    async fn the_user_answers_codex_requests() {
        let f = fixture(WRITES);
        let answered = f.answer(Verdict::Deny);
        f.turn("Écris neuf.txt").await;
        answered.await.unwrap();
        assert!(f.seen().iter().any(|e| e.contains("PermissionRequest") && e.contains("Écrire neuf.txt") && e.contains("ordinary: true")), "{:#?}", f.seen());
        assert!(f.seen().iter().any(|e| e == "result true refusé"), "{:#?}", f.seen());
        assert!(!f.dir.join("neuf.txt").exists());
        assert!(f.log("heard.log").contains("-32601"), "une demande inconnue ne le laisse pas attendre");

        let answered = f.answer(Verdict::Allow);
        f.turn("Encore").await;
        answered.await.unwrap();
        assert_eq!(std::fs::read_to_string(f.dir.join("neuf.txt")).unwrap(), "bonjour\n");
    }

    /// En Auto, un fichier ordinaire passe seul ; une commande, une suppression et un fichier
    /// qui peut lancer des commandes se demandent.
    #[tokio::test]
    async fn in_auto_mode_only_ordinary_files_pass() {
        let f = fixture(WRITES);
        f.state.store.set_session_mode(&f.session, "auto").unwrap();
        f.turn("Écris neuf.txt").await;
        assert!(!asked(&f) && f.dir.join("neuf.txt").exists(), "{:#?}", f.seen());

        let deletes = WRITES.replace(r#""type":"add""#, r#""type":"delete""#);
        for scenario in [RUNS.to_string(), deletes, format!("file=.mcp.json\n{WRITES}")] {
            f.events.lock().unwrap().clear();
            f.plays(&scenario);
            let answered = f.answer(Verdict::Deny);
            f.turn("Encore").await;
            answered.await.unwrap();
            assert!(asked(&f), "{:#?}", f.seen());
        }
        assert!(f.seen().iter().any(|e| e.contains("peut lancer des commandes")), "{:#?}", f.seen());
        assert!(!f.dir.join(".mcp.json").exists());
    }

    /// Sans clavier, tout est refusé sans déranger l'utilisateur ; quand il le reçoit, sa conversation est
    /// rouverte avec ses connecteurs.
    #[tokio::test]
    async fn without_the_keyboard_codex_writes_nothing() {
        let f = fixture(WRITES);
        f.state.store.set_session_mode(&f.session, "full").unwrap();
        run_turn(Ctx { writes: false, ..f.ctx() }, f.agent.clone(), "Écris neuf.txt".into()).await;
        assert!(!asked(&f) && !f.dir.join("neuf.txt").exists(), "{:#?}", f.seen());
        let sent = last_turn(&f);
        assert_eq!((&sent["approvalPolicy"], &sent["sandboxPolicy"]["type"]), (&json!("never"), &json!("readOnly")));
        assert_eq!(f.heard("thread/start")[0]["params"]["config"]["mcp_servers"]["figma"]["enabled"], false);

        f.turn("Maintenant oui").await;
        assert_eq!(f.log("starts.log").lines().count(), 2);
        assert!(f.heard("thread/resume")[0]["params"]["config"]["mcp_servers"]["figma"].is_null());
        assert_eq!(last_turn(&f)["sandboxPolicy"]["type"], "dangerFullAccess");
    }

    #[tokio::test]
    async fn stopping_the_turn_tells_codex() {
        let f = fixture(
            r#"
item started '{"type":"commandExecution","id":"c1","command":"sleep 100","status":"inProgress","commandActions":[]}'
hear
ends interrupted
"#,
        );
        let ctx = f.ctx();
        let cancel = ctx.cancel.clone();
        let turn = tokio::spawn(run_turn(ctx, f.agent.clone(), "Attends".into()));
        while !f.seen().iter().any(|e| e.starts_with("call bash")) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let begun = std::time::Instant::now();
        cancel.cancel();
        turn.await.unwrap();
        assert!(begun.elapsed() < rpc::STOP_GRACE, "Codex a conclu de lui-même");
        assert_eq!(f.heard("turn/interrupt")[0]["params"]["turnId"], "u1");
        assert_eq!(f.stored(), ["user Attends", "assistant [bash]", "tool interrompu"]);
    }

    /// Ce qui empêche Codex de répondre est dit, avec la marche à suivre, et le tour suivant repart.
    #[tokio::test]
    async fn what_stops_codex_is_said() {
        let f = fixture("echo 'panne' >&2\nexit 3\n");
        std::fs::write(f.dir.join("outils/logged-out"), "").unwrap();
        f.turn("Bonjour").await;
        assert!(f.seen().iter().any(|e| e.starts_with("Error Faux CLI n'est pas connecté") && e.contains("login`")), "{:#?}", f.seen());

        std::fs::remove_file(f.dir.join("outils/logged-out")).unwrap();
        f.turn("Encore").await;
        assert!(f.seen().iter().any(|e| e.starts_with("Error Faux CLI s'est arrêté.") && e.contains("panne")), "{:#?}", f.seen());

        f.plays(r#"ends failed '{"message":"Trop.","codexErrorInfo":"usageLimitExceeded"}'"#);
        f.turn("Encore").await;
        assert!(f.seen().iter().any(|e| e.contains("limite de ton abonnement")), "{:#?}", f.seen());
        f.plays(READS);
        f.turn("Encore").await;
        assert_eq!(f.stored().last().unwrap(), "assistant Le mot est pamplemousse.");
    }

    /// Les outils qui ne se disent qu'une fois finis, les connecteurs, et un fichier par carte.
    #[test]
    fn other_items_take_willy_cards() {
        let mut t = Translator::new(Path::new("/projet"), "t1", "Codex");
        let mut done = |item: Value| shown(&t.read("item/completed", &json!({ "threadId": "t1", "item": item }))).into_iter().filter(|s| !s.starts_with("store")).collect::<Vec<_>>();
        assert_eq!(done(json!({"type": "webSearch", "id": "w1", "query": "willy", "action": {"type": "search"}})), [r#"call web_search {"query":"willy"}"#, "result false ok"]);
        assert_eq!(done(json!({"type": "webSearch", "id": "w2", "query": "", "action": {"type": "openPage", "url": "https://a.fr"}})), [r#"call web_fetch {"url":"https://a.fr"}"#, "result false ok"]);
        assert_eq!(
            done(json!({"type": "mcpToolCall", "id": "p1", "server": "figma", "tool": "lire", "arguments": {"n": 1}, "status": "failed", "error": {"message": "non"}})),
            [r#"call mcp__figma__lire {"n":1}"#, "result true non"]
        );
        assert_eq!(
            done(json!({"type": "fileChange", "id": "f1", "status": "completed", "changes": [
                {"path": "/projet/a", "kind": {"type": "update"}, "diff": "@@ -1 +1 @@\n-x\n+y\n"},
                {"path": "/projet/b", "kind": {"type": "delete"}, "diff": "z"},
            ]})),
            [r#"call edit_file {"path":"a","old_string":"x\n","new_string":"y\n"}"#, r#"call delete_file {"path":"b"}"#, "result false ok", "result false ok"]
        );
        assert_eq!(done(json!({"type": "commandExecution", "id": "c1", "command": "false", "status": "failed", "exitCode": 1, "aggregatedOutput": ""}))[1], "result true [code de sortie 1]");
    }

    /// Le vrai Codex, sur le compte de l'utilisateur (deux messages courts) :
    /// `cargo test real_codex -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn real_codex_reads_then_writes() {
        let mut f = fixture("");
        f.agent.command = "codex".into();
        std::fs::write(f.dir.join("mot.txt"), "pamplemousse\n").unwrap();
        let ask = "Lis le fichier mot.txt et réponds seulement par le mot qu'il contient.";
        run_turn(Ctx { writes: false, ..f.ctx() }, f.agent.clone(), ask.into()).await;
        println!("{:#?}", f.seen());
        assert!(!f.seen().iter().any(|e| e.starts_with("Error")));
        assert!(f.stored().last().unwrap().contains("pamplemousse"));

        f.state.store.set_session_mode(&f.session, "auto").unwrap();
        // Il peut demander plusieurs fois : pour la commande, et s'il remplace le fichier en le supprimant.
        let turn = f.turn("Avec apply_patch, remplace ce mot par « kiwi » dans mot.txt, puis lance la commande `touch fait.txt`. Réponds en une phrase.");
        let yes = async {
            loop {
                f.answer(Verdict::Allow).await.unwrap();
            }
        };
        tokio::select! { _ = turn => {}, _ = yes => {} }
        println!("{:#?}", f.seen());
        assert_eq!(std::fs::read_to_string(f.dir.join("mot.txt")).unwrap(), "kiwi\n");
        assert!(f.dir.join("fait.txt").exists());
    }
}
