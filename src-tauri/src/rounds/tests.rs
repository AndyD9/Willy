use super::*;
use crate::bots::presets;

fn team() -> Vec<Bot> {
    let mut bots = presets();
    bots.truncate(2);
    bots.push(Bot { id: "deux".into(), name: "Léza Deux".into(), ..bots[1].clone() });
    bots
}

#[test]
fn bots_are_cited_by_name_in_the_order_of_the_text() {
    let team = team();
    let all: Vec<&Bot> = team.iter().collect();
    let cases: [(&str, &[&str]); 14] = [
        ("@Léza corrige, puis @zabrico relit", &["leza", "zabrico"]),
        ("@LEZA, @leza : deux fois le même", &["leza"]),
        ("(@Léza) et « @Zabrico »", &["leza", "zabrico"]),
        ("demande à @Léza.", &["leza"]),
        ("@Léza Deux relit", &["deux"]),
        ("@tous votre avis ?", &["zabrico", "leza", "deux"]),
        ("@Zabrico d'abord, puis @tous", &["zabrico", "leza", "deux"]),
        ("Léza a raison", &[]),
        ("moi@leza.fr", &[]),
        ("@leza/notes.md et @leza.md", &[]),
        ("@Lézard", &[]),
        ("lis `@Léza` et ce ` seul, @Zabrico", &["zabrico"]),
        ("```\n@Léza\n```\n@Zabrico", &["zabrico"]),
        ("> @Léza a dit\nnon", &[]),
    ];
    for (text, expected) in cases {
        assert_eq!(cited(text, &all), expected, "{text}");
    }
    // Un bot absent n'est pas trouvé ; un accent écrit à part se lit pareil.
    assert_eq!(cited("@Léza", &all[..1]), Vec::<String>::new());
    assert_eq!(cited("@Le\u{301}za", &all), ["leza"]);
}

fn waiting(round: &Round) -> Vec<(&str, Option<&str>)> {
    round.queue.iter().map(|c| (c.bot.as_str(), if let By::Bot(by) = &c.by { Some(by.as_str()) } else { None })).collect()
}

#[test]
fn a_called_bot_goes_first_and_calls_are_counted() {
    let mut round = Round::default();
    round.open("a", vec!["b".into(), "c".into()]);
    assert_eq!(waiting(&round), [("b", None), ("c", None)]);
    // « d » passe devant ; « c » attendait déjà : il avance sans compter.
    assert!(round.call("a", vec!["d".into(), "c".into()], 2).is_empty());
    assert_eq!((waiting(&round), round.used), (vec![("d", Some("a")), ("c", Some("a")), ("b", None)], 1));
    // Au plafond, les suivants sont écartés.
    assert_eq!(round.call("d", vec!["e".into(), "f".into()], 2), ["f"]);
    assert_eq!((waiting(&round)[0], round.used), (("e", Some("d")), 2));
    // Un nouveau message remet le compte à zéro et passe devant ; ceux qui attendaient suivent.
    round.open("c", vec!["b".into()]);
    assert_eq!((waiting(&round), round.used), (vec![("b", None), ("e", Some("d")), ("d", Some("a"))], 0));
}

/// Une session lancée du salon : un relecteur déjà entendu n'est pas rappelé, celui qui écrit l'est toujours ;
/// un nouveau message rouvre la relecture.
#[test]
fn a_reviewer_reviews_once_per_message() {
    let mut round = Round::default();
    round.open("leza", vec!["zandoli".into()]);
    round.spoken("leza");
    round.spoken("zandoli");
    assert_eq!(round.not_heard(vec!["leza".into()], "leza"), ["leza"]);
    round.spoken("leza");
    assert!(round.not_heard(vec!["zandoli".into()], "leza").is_empty());
    assert_eq!(round.not_heard(vec!["pelikan".into(), "zandoli".into()], "leza"), ["pelikan"]);
    round.open("leza", vec![]);
    assert_eq!(round.not_heard(vec!["zandoli".into()], "leza"), ["zandoli"]);
}

/// Les vrais bots, dans un projet jetable : Léza (Claude Code, sur l'abonnement de l'utilisateur, petit
/// modèle : cinq messages courts) et Zabrico (modèle local, voir `test_settings`). Léza corrige et
/// fait relire, Zabrico ne peut pas écrire, et chacun sait encore qui a dit quoi après un redémarrage.
/// `cargo test real_bots -- --ignored --nocapture`
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "vrai modèle et vrai Claude Code"]
async fn real_bots_work_together() {
    use crate::bots::{Engine, LEZA, ZABRICO};
    use crate::feed::Happening;
    use crate::state::{AppState, Decision, Verdict};
    use crate::store::Store;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    const BUG: &str = "def moyenne(valeurs):\n    return sum(valeurs) / (len(valeurs) - 1)\n";
    const CHECK: &str = "from calc import moyenne\n\nassert moyenne([2, 4]) == 3\nprint('ok')\n";

    let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
    let project = dir.join("projet");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("calc.py"), BUG).unwrap();
    std::fs::write(project.join("test_calc.py"), CHECK).unwrap();
    let store = Store::open(&dir.join("t.db")).unwrap();
    let mut settings = crate::types::test_settings();
    settings.permission_mode = "auto".into();
    settings.bots.iter_mut().find(|b| b.id == LEZA).unwrap().engine =
        Engine::Cli { agent: "claude".into(), model: std::env::var("WILLY_TEST_CLAUDE").unwrap_or_else(|_| "haiku".into()) };
    store.save_settings(&settings).unwrap();
    let session = store.create_session(&store.add_project(project.to_str().unwrap()).unwrap().id).unwrap().id;
    store.set_lead(&session, LEZA).unwrap();
    store.invite(&session, ZABRICO).unwrap();

    let events: Arc<Mutex<Vec<(String, AgentEvent)>>> = Arc::default();
    let open = |store: Store| {
        let state = Arc::new(AppState::new(store, dir.clone()));
        let (sink, weak) = (events.clone(), Arc::downgrade(&state));
        let watching = state.feed.subscribe(Box::new(move |e| {
            let Happening::Agent(env) = &e.what else { return };
            let bot = env.bot.clone().unwrap_or_default();
            match &env.event {
                AgentEvent::TextDelta { .. } | AgentEvent::ReasoningDelta { .. } => return,
                AgentEvent::PermissionRequest { request_id, detail, .. } => {
                    // Seul le test du projet est autorisé.
                    let test = ["python test_calc.py", "python3 test_calc.py"].contains(&detail.trim());
                    let verdict = if test { Verdict::Allow } else { Verdict::Deny };
                    let (state, id) = (weak.clone(), request_id.clone());
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(200));
                        if let Some(state) = state.upgrade() {
                            state.answer(&id, Decision::from_user(verdict));
                        }
                    });
                }
                _ => {}
            }
            let shown: String = format!("{:?}", env.event).chars().take(240).collect();
            println!("  [{bot}] {shown}");
            sink.lock().unwrap().push((bot, env.event.clone()));
        }));
        (state, watching)
    };
    // Un message, jusqu'à la fin de toute la file ; renvoie les réponses, avec leur auteur.
    let ask = async |state: &Arc<AppState>, text: &str| -> Vec<(String, String)> {
        println!("\n>>> {text}");
        let before = state.store.all_messages(&session).unwrap().len();
        crate::runner::send(state, &session, text.into()).unwrap();
        for _ in 0..600 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let idle = |s: &mut crate::state::SessionState| !s.is_busy();
            if state.session(&session, idle) {
                tokio::time::sleep(Duration::from_millis(500)).await;
                if state.session(&session, idle) {
                    break;
                }
            }
        }
        let said: Vec<(String, String)> = state.store.all_messages(&session).unwrap()[before..]
            .iter()
            .filter(|m| m.parent.is_none() && m.message.role == "assistant" && !m.message.content.trim().is_empty())
            .map(|m| (m.message.bot.clone().unwrap_or_default(), m.message.content.clone()))
            .collect();
        for (bot, text) in &said {
            println!("<<< {bot} : {text}");
        }
        said
    };
    let by = |said: &[(String, String)]| said.iter().map(|(bot, _)| bot.clone()).collect::<Vec<_>>();
    let calc = || std::fs::read_to_string(project.join("calc.py")).unwrap();

    // Léza corrige, puis appelle Zabrico.
    let (state, watching) = open(store);
    let said = ask(&state, "@Léza corrige le bug de moyenne() dans calc.py. Ensuite, fais relire ta correction par Zabrico.").await;
    assert_ne!(calc(), BUG, "rien n'est corrigé");
    let authors = by(&said);
    assert_eq!(authors.first().map(String::as_str), Some(LEZA));
    assert!(authors.iter().any(|b| b == ZABRICO), "Zabrico n'a pas été appelé : {authors:?}");

    // Zabrico n'a pas le clavier : même si on le lui demande, il n'écrit pas.
    let fixed = calc();
    let said = ask(&state, "@Zabrico ajoute toi-même une docstring à moyenne() dans calc.py.").await;
    assert!(!said.is_empty());
    let wrote_as = |bot: &'static str| {
        move |e: &(String, AgentEvent)| {
            matches!(&e.1, AgentEvent::ToolCall { name, .. } if matches!(name.as_str(), "write_file" | "edit_file" | "bash"))
                && e.0 == bot
        }
    };
    assert!(!events.lock().unwrap().iter().any(wrote_as(ZABRICO)), "Zabrico a écrit sans le clavier");
    // Il a pu passer la demande à Léza, qui a le clavier.
    if !by(&said).iter().any(|b| b == LEZA) {
        assert_eq!(calc(), fixed, "Zabrico a écrit sans le clavier");
    }

    // Les deux, dans l'ordre demandé.
    let said = ask(&state, "@Zabrico puis @Léza : donnez chacun un seul fruit, différent de celui de l'autre. Un mot chacun.").await;
    assert_eq!(by(&said), [ZABRICO, LEZA]);
    let [fruits, other] = [0, 1].map(|i: usize| said[i].1.to_lowercase());

    // Redémarrage : le fil garde ses auteurs, et Léza sait ce que Zabrico a dit.
    let authors = |state: &AppState| {
        state.store.all_messages(&session).unwrap().into_iter().map(|m| m.message.bot).collect::<Vec<_>>()
    };
    let before = authors(&state);
    drop(watching);
    drop(state);
    let (state, _watching) = open(Store::open(&dir.join("t.db")).unwrap());
    assert_eq!(authors(&state), before);
    let said = ask(&state, "Sans lire de fichier : quel fruit Zabrico a-t-il donné ? Un mot.").await;
    assert_eq!(by(&said), [LEZA]);
    let fruit = said[0].1.trim_matches(|c: char| !c.is_alphabetic()).to_lowercase();
    assert!(fruits.contains(&fruit) && !other.contains(&fruit), "{fruit} / {fruits} / {other}");

    // Le clavier change de main : c'est au tour de Léza de ne plus pouvoir écrire.
    state.store.set_lead(&session, ZABRICO).unwrap();
    let from = events.lock().unwrap().len();
    let fixed = calc();
    let said = ask(&state, "@Léza ajoute toi-même le commentaire « # relu » en première ligne de calc.py.").await;
    assert!(!said.is_empty());
    assert!(!events.lock().unwrap()[from..].iter().any(wrote_as(LEZA)), "Léza a écrit sans le clavier");
    if !by(&said).iter().any(|b| b == ZABRICO) {
        assert_eq!(calc(), fixed);
    }
    let failed: Vec<String> =
        events.lock().unwrap().iter().filter(|(_, e)| matches!(e, AgentEvent::Error { .. })).map(|e| format!("{e:?}")).collect();
    assert!(failed.is_empty(), "{failed:?}");
    std::fs::remove_dir_all(&dir).ok();
}
