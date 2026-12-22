use super::*;
use crate::agents::shown::kind;

fn translator() -> Translator {
    Translator::new(Path::new("/projet"), "Claude Code")
}

fn events(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .flat_map(|s| match s {
            Step::Keep(pictures) => vec![format!("keep {}", pictures.len())],
            Step::Emit(parent, e) => vec![placed(parent, e)],
            Step::Store(parent, m, e) => vec![format!("store {}", m.role), placed(parent, e)],
            Step::Plan(items) => vec![format!("plan {}", items.len())],
            Step::Ask(a) => vec![format!("ask {}", a.tool)],
            Step::Started => vec!["started".into()],
            Step::Unsupported(_) => vec!["unsupported".into()],
            Step::Finished(r) => vec![format!("finished {}", r.is_ok())],
        })
        .collect()
}

/// L'événement, précédé du fil du sous-agent s'il y est.
fn placed(parent: &Option<String>, e: &AgentEvent) -> String {
    format!("{}{}", parent.as_deref().map(|p| format!("[{p}] ")).unwrap_or_default(), kind(e))
}

/// Sans connexion au compte, Claude Code répond « Not logged in » dans un faux message du modèle
/// (événements relevés sur Claude Code 2.1.202) : Willy dit quoi faire, sans afficher ce message.
#[test]
fn a_cli_that_is_not_logged_in_says_how_to_log_in() {
    let mut t = translator();
    let init = json!({"type":"system","subtype":"init","cwd":"/projet","session_id":"s","model":"claude-haiku-4-5","permissionMode":"default","apiKeySource":"none"});
    assert_eq!(events(&t.read(&init)), ["started"]);
    assert!(t.read(&json!({"type":"system","subtype":"status","status":"requesting","session_id":"s"})).is_empty());
    let said = json!({"type":"assistant","message":{"model":"<synthetic>","role":"assistant","content":[{"type":"text","text":"Not logged in · Please run /login"}]},
        "parent_tool_use_id":null,"session_id":"s","error":"authentication_failed"});
    assert!(t.read(&said).is_empty());
    let result = json!({"type":"result","subtype":"success","is_error":true,"result":"Not logged in · Please run /login","num_turns":1});
    match &t.read(&result)[..] {
        [Step::Finished(Err(message))] => assert!(message.contains("/login") && message.contains("n'est pas connecté"), "{message}"),
        other => panic!("{other:?}"),
    }
}

/// Le texte arrive au fil de l'eau, puis en entier : il n'est affiché qu'une fois, et enregistré.
#[test]
fn streamed_text_is_shown_once_and_stored() {
    let mut t = translator();
    let delta = |text: &str| json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":text}},"parent_tool_use_id":null});
    assert_eq!(events(&t.read(&delta("Bon"))), ["text Bon"]);
    assert_eq!(events(&t.read(&delta("jour"))), ["text jour"]);
    // Les autres événements du flux (fin de bloc, par exemple) ne s'affichent pas.
    assert!(t.read(&json!({"type":"stream_event","event":{"type":"content_block_stop","index":0}})).is_empty());
    let whole =
        json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Bonjour"}]},"parent_tool_use_id":null});
    assert_eq!(events(&t.read(&whole)), ["store assistant", "end"]);
    // Que les blocs complets arrivent un par un ou tous à la fin, rien n'est répété.
    let thinking = json!({"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"Voyons."}},"parent_tool_use_id":null});
    t.read(&json!({"type":"stream_event","event":{"type":"message_start"},"parent_tool_use_id":null}));
    assert_eq!(events(&t.read(&thinking)), ["reasoning Voyons."]);
    assert_eq!(events(&t.read(&delta("Fait."))), ["text Fait."]);
    let block = |b: Value| json!({"type":"assistant","message":{"role":"assistant","content":[b]},"parent_tool_use_id":null});
    assert!(t.read(&block(json!({"type":"thinking","thinking":"Voyons."}))).is_empty());
    assert_eq!(events(&t.read(&block(json!({"type":"text","text":"Fait."})))), ["store assistant", "end"]);
    // Le même texte redit ensuite sans flux est bien affiché.
    assert_eq!(events(&t.read(&block(json!({"type":"text","text":"Fait."})))), ["text Fait.", "store assistant", "end"]);
    // Sans flux (message d'un sous-agent, par exemple), le texte entier est affiché.
    let sub =
        json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Trouvé"}]},"parent_tool_use_id":"t9"});
    assert_eq!(events(&t.read(&sub)), ["[t9] text Trouvé", "store assistant", "[t9] end"]);
}

/// Les outils de Claude Code prennent le nom et les arguments de ceux de Willy : même carte dans
/// le fil, chemins relatifs au dossier de la session.
#[test]
fn claude_code_tools_use_willys_vocabulary() {
    let mut t = translator();
    let call = |id: &str, name: &str, input: Value| json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":id,"name":name,"input":input}]},"parent_tool_use_id":null});
    let steps = t.read(&call("t1", "Edit", json!({"file_path":"/projet/src/a.rs","old_string":"x","new_string":"y"})));
    assert_eq!(events(&steps), ["end", "store assistant", r#"call edit_file {"path":"src/a.rs","old_string":"x","new_string":"y"}"#]);
    let steps = t.read(&call("t2", "Bash", json!({"command":"cargo test","description":"Lance les tests"})));
    assert_eq!(events(&steps)[2], r#"call bash {"command":"cargo test"}"#);
    // Hors du dossier : le chemin reste entier. Outil inconnu de Willy : tel quel.
    let steps = t.read(&call("t3", "Read", json!({"file_path":"/etc/hosts"})));
    assert!(events(&steps)[2].contains(r#""path":"/etc/hosts""#), "{:?}", events(&steps));
    let steps = t.read(&call("t4", "WebSearch", json!({"query":"rust"})));
    assert_eq!(events(&steps)[2], r#"call WebSearch {"query":"rust"}"#);
    // Sa liste de tâches devient le plan de la session.
    let todos = json!({"todos":[{"content":"Lire","status":"completed","activeForm":"Lecture"},{"content":"Écrire","status":"in_progress","activeForm":"Écriture"}]});
    assert_eq!(events(&t.read(&call("t5", "TodoWrite", todos))).last().unwrap(), "plan 2");

    // Le résultat porte le nom de l'outil de Willy.
    let result = json!({"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t2","content":[{"type":"text","text":"ok"}],"is_error":false}]},"parent_tool_use_id":null});
    let steps = t.read(&result);
    assert_eq!(events(&steps), ["store tool", "result false ok"]);
    match &steps[0] {
        Step::Store(None, m, _) => assert_eq!((m.name.as_deref(), m.tool_call_id.as_deref()), (Some("bash"), Some("t2"))),
        other => panic!("{other:?}"),
    }
}

/// Une demande d'autorisation est posée là où est l'outil (le fil d'un sous-agent, s'il vient de
/// lui), avec le titre et le détail que Willy donne à ses propres outils.
#[test]
fn a_permission_request_lands_where_the_tool_is() {
    let mut t = translator();
    let call = json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Write","input":{"file_path":"/projet/a.txt","content":"ok"}}]},"parent_tool_use_id":"agent1"});
    t.read(&call);
    let ask = json!({"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Write","input":{"file_path":"/projet/a.txt","content":"ok"},"tool_use_id":"t1"}});
    match &t.read(&ask)[..] {
        [Step::Ask(a)] => {
            assert_eq!(
                (a.request_id.as_str(), a.tool.as_str(), a.title.as_str(), a.detail.as_str()),
                ("r1", "write_file", "Écrire a.txt", "ok")
            );
            assert_eq!((a.parent.as_deref(), a.call.as_deref()), (Some("agent1"), Some("t1")));
            assert_eq!(a.input["file_path"], "/projet/a.txt");
        }
        other => panic!("{other:?}"),
    }
    // Une demande que Willy ne connaît pas reçoit une réponse : le CLI n'attend pas pour rien.
    let other = json!({"type":"control_request","request_id":"r2","request":{"subtype":"hook_callback"}});
    assert_eq!(events(&t.read(&other)), ["unsupported"]);
}

#[test]
fn a_failed_turn_says_why() {
    let t = translator();
    let why = |v: Value| t.result(&v).unwrap_err();
    assert!(t.result(&json!({"type":"result","subtype":"success","is_error":false,"result":"fait"})).is_ok());
    assert!(why(json!({"subtype":"error_max_turns","is_error":true})).contains("nombre maximal d'étapes"));
    assert!(why(json!({"subtype":"success","is_error":true,"result":"API Error: 529"})).contains("API Error: 529"));
    assert!(why(json!({"subtype":"error_during_execution","is_error":true})).contains("error during execution"));
}

/// Une capture renvoyée par un outil : gardée d'abord, puis citée par le résultat affiché et enregistré.
#[test]
fn a_picture_in_a_tool_result_is_kept_for_the_transcript() {
    let mut t = translator();
    let source = json!({"type": "base64", "media_type": "image/png", "data": crate::images::PIXEL});
    let result = json!({"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":[{"type":"text","text":"vu"},{"type":"image","source":source}]}]},"parent_tool_use_id":null});
    let steps = t.read(&result);
    assert_eq!(events(&steps), ["keep 1", "store tool", "result false vu\n[image]"]);
    let Step::Keep(pictures) = &steps[0] else { panic!() };
    let Step::Store(_, stored, AgentEvent::ToolResult { images, .. }) = &steps[1] else { panic!() };
    assert_eq!(images, &[pictures[0].name.clone()]);
    assert_eq!(&stored.images, images);
}
