use super::*;

fn env(event: AgentEvent) -> EventEnvelope {
    EventEnvelope { session_id: "s".into(), parent: None, event }
}

fn text(t: &str) -> EventEnvelope {
    env(AgentEvent::TextDelta { text: t.into() })
}

fn ask(id: &str) -> EventEnvelope {
    let (tool, title, detail) = ("bash".into(), "Exécuter une commande".into(), "cargo test".into());
    env(AgentEvent::PermissionRequest { request_id: id.into(), call: Some("c1".into()), tool, title, detail })
}

/// Ce qu'un client a reçu : le numéro, et le texte ou le genre.
type Seen = Arc<Mutex<Vec<(u64, String)>>>;

/// Un client qui note ce qu'il reçoit.
fn client(feed: &Feed, from: Option<&Position>) -> (Subscription, Resume, Seen) {
    let seen = Seen::default();
    let sink = seen.clone();
    let (sub, resume) = feed.subscribe(
        from,
        Box::new(move |e| {
            let what = match &e.what {
                Happening::Agent(EventEnvelope { event: AgentEvent::TextDelta { text }, .. }) => text.clone(),
                other => serde_json::to_value(other).unwrap()["kind"].as_str().unwrap().into(),
            };
            sink.lock().unwrap().push((e.seq, what));
        }),
    );
    (sub, resume, seen)
}

#[test]
fn every_client_gets_the_same_numbered_events_until_it_leaves() {
    let feed = Feed::default();
    let (_a, _, window) = client(&feed, None);
    let (b, _, phone) = client(&feed, None);
    feed.agent(&text("un"));
    feed.signal("settings", "");
    assert_eq!(*window.lock().unwrap(), [(1, "un".to_string()), (2, "signal".into())]);
    assert_eq!(*window.lock().unwrap(), *phone.lock().unwrap());
    drop(b);
    feed.agent(&text("deux"));
    assert_eq!((window.lock().unwrap().len(), phone.lock().unwrap().len()), (3, 2));
}

/// Plusieurs tours écrivent en même temps : aucun client ne voit les numéros dans le désordre.
#[test]
fn events_published_from_several_threads_arrive_in_order() {
    let feed = Feed::default();
    let (_w, _, seen) = client(&feed, None);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| (0..500).for_each(|_| feed.agent(&text("x"))));
        }
    });
    let seqs: Vec<u64> = seen.lock().unwrap().iter().map(|e| e.0).collect();
    assert_eq!(seqs, (1..=2000).collect::<Vec<_>>());
}

#[test]
fn a_client_cut_in_the_middle_of_a_text_gets_the_rest_and_only_that() {
    let feed = Feed::default();
    let (link, _, before) = client(&feed, None);
    feed.agent(&text("Je "));
    let at = feed.position();
    drop(link);
    feed.agent(&text("lis "));
    feed.agent(&text("le "));
    let (_back, resume, after) = client(&feed, Some(&at));
    feed.agent(&text("fichier."));
    assert_eq!(resume, Resume::Continued);
    let whole: String = before.lock().unwrap().iter().chain(after.lock().unwrap().iter()).map(|e| e.1.as_str()).collect();
    assert_eq!(whole, "Je lis le fichier.");
    // Rien de manqué : il continue, sans rien recevoir de plus.
    let (_up_to_date, resume, seen) = client(&feed, Some(&feed.position()));
    assert_eq!((resume, seen.lock().unwrap().len()), (Resume::Continued, 0));
}

#[test]
fn a_client_gone_for_too_long_or_from_another_launch_reads_again() {
    let feed = Feed::default();
    feed.agent(&text("un"));
    let old = feed.position();
    let other = Position { launch: "avant".into(), ..old.clone() };
    let ahead = Position { seq: 99, ..old.clone() };
    for from in [None, Some(&other), Some(&ahead)] {
        let (_s, resume, seen) = client(&feed, from);
        assert_eq!((resume, seen.lock().unwrap().len()), (Resume::Reread, 0), "{from:?}");
    }
    // De gros résultats d'outils poussent les plus anciens dehors.
    let content = "x".repeat(KEPT_BYTES / 4);
    for _ in 0..6 {
        feed.agent(&env(AgentEvent::ToolResult { id: "t".into(), content: content.clone(), is_error: false, images: vec![] }));
    }
    assert!(feed.inner.lock().unwrap().recent_bytes <= KEPT_BYTES);
    assert_eq!(client(&feed, Some(&old)).1, Resume::Reread);
}

fn replayed(feed: &Feed) -> Vec<serde_json::Value> {
    feed.snapshot("s").live.iter().map(|e| serde_json::to_value(&e.event).unwrap()).collect()
}

#[test]
fn the_snapshot_holds_what_is_not_stored_yet() {
    let feed = Feed::default();
    feed.agent(&env(AgentEvent::TurnStart));
    feed.agent(&env(AgentEvent::ReasoningDelta { text: "Voyons".into() }));
    feed.agent(&text("Je "));
    feed.agent(&text("lance"));
    let live = replayed(&feed);
    assert_eq!(live.len(), 2, "{live:?}");
    assert_eq!((&live[0]["text"], &live[1]["text"]), (&"Voyons".into(), &"Je lance".into()));
    feed.agent(&env(AgentEvent::AssistantEnd));
    feed.agent(&env(AgentEvent::ToolCall { id: "c1".into(), name: "bash".into(), arguments: "{}".into() }));
    assert_eq!(feed.open_call("s", None).as_deref(), Some("c1"));
    feed.agent(&ask("p1"));
    feed.agent(&ask("p2"));
    feed.agent(&env(AgentEvent::PermissionResolved { request_id: "p1".into(), allowed: true }));
    assert_eq!(feed.asks("s"), ["p2"]);
    let live = replayed(&feed);
    assert_eq!(live.iter().map(|e| e["type"].as_str().unwrap()).collect::<Vec<_>>(), ["tool_call", "permission_request"]);
    assert_eq!(live[1]["detail"], "cargo test");
    assert_eq!(live[1]["call"], "c1");

    // Tour échoué : il ne reste que la raison, jusqu'au tour suivant.
    feed.agent(&env(AgentEvent::Error { message: "serveur injoignable".into() }));
    feed.agent(&env(AgentEvent::TurnEnd { outcome: Outcome::Failed, next: false }));
    assert!(feed.asks("s").is_empty());
    assert_eq!(replayed(&feed).iter().map(|e| e["message"].as_str().unwrap()).collect::<Vec<_>>(), ["serveur injoignable"]);
    feed.agent(&env(AgentEvent::TurnStart));
    assert!(replayed(&feed).is_empty());
}

/// La forme que lisent les clients (`EventEnvelope` dans src/api.ts).
#[test]
fn events_have_the_shape_the_clients_read() {
    let seen: Arc<Mutex<Vec<serde_json::Value>>> = Arc::default();
    let sink = seen.clone();
    let feed = Feed::default();
    let (_link, _) = feed.subscribe(None, Box::new(move |e| sink.lock().unwrap().push(serde_json::to_value(e).unwrap())));
    feed.agent(&env(AgentEvent::TurnEnd { outcome: Outcome::Failed, next: true }));
    feed.signal("sessions", "p1");
    assert_eq!(
        *seen.lock().unwrap(),
        [
            serde_json::json!({
                "seq": 1, "kind": "agent", "session_id": "s", "parent": null,
                "event": { "type": "turn_end", "outcome": "failed", "next": true }
            }),
            serde_json::json!({ "seq": 2, "kind": "signal", "name": "sessions", "payload": "p1" }),
        ]
    );
}
