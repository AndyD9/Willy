use super::specs::*;
use super::*;

#[test]
fn addresses_are_completed_and_local_ones_recognised() {
    let dir = crate::testing::temp_dir();
    std::fs::write(dir.join("ma page.html"), "<p>x</p>").unwrap();
    assert_eq!(target_url(&dir, "https://exemple.fr/a"), "https://exemple.fr/a");
    assert_eq!(target_url(&dir, " localhost:3000/x "), "http://localhost:3000/x");
    let file = target_url(&dir, "ma page.html");
    assert!(file.starts_with("file://") && file.ends_with("/ma%20page.html"), "{file}");

    for local in ["http://localhost:3000/a", "http://127.0.0.1", "https://app.localhost/x?y", "http://[::1]:8080/", &file, "about:blank"] {
        assert!(is_local(local), "{local}");
    }
    // Un nom qui ressemble à localhost, ou localhost en identifiant, reste une adresse distante.
    for remote in [
        "https://exemple.fr",
        "http://localhost.exemple.fr/",
        "http://localhost@exemple.fr/",
        "http://exemple.fr/?u=localhost",
        "ftp://localhost",
    ] {
        assert!(!is_local(remote), "{remote}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_page_is_described_with_numbered_elements() {
    let state = json!({
        "title": "Connexion", "url": "http://localhost:3000/login", "width": 390, "height": 844, "pageHeight": 1600, "scrollY": 200,
        "elements": [
            { "n": 1, "kind": "input email", "label": "Adresse", "value": "a@b.fr", "checked": false, "disabled": false },
            { "n": 2, "kind": "input checkbox", "label": "Rester connecté", "value": "", "checked": true, "disabled": false },
            { "n": 3, "kind": "button", "label": "Entrer", "value": "", "checked": false, "disabled": true },
        ],
        "more": true, "text": "Bienvenue\n",
    });
    let text = describe(&state);
    assert!(
        text.starts_with("Page: Connexion\nURL: http://localhost:3000/login\nViewport: 390×844 (page height 1600, scrolled to 200)"),
        "{text}"
    );
    assert!(
        text.contains(
            "[1] input email \"Adresse\" = \"a@b.fr\"\n[2] input checkbox \"Rester connecté\" (checked)\n[3] button \"Entrer\" (disabled)"
        ),
        "{text}"
    );
    assert!(text.contains("more elements further down") && text.ends_with("Text:\nBienvenue"), "{text}");
    assert!(describe(&json!({ "title": "", "url": "about:blank", "elements": [] })).contains("No interactive element."));
}

#[test]
fn sizes_stay_within_bounds_and_the_tools_are_declared() {
    assert_eq!(size_arg(&json!({}), (1280, 800)), (1280, 800));
    assert_eq!(size_arg(&json!({ "width": 390, "height": 844 }), (1280, 800)), (390, 844));
    assert_eq!(size_arg(&json!({ "width": 10, "height": 99999 }), (1280, 800)), (320, 2000));
    assert_eq!(size_arg(&json!({ "width": "390", "height": "abc" }), (1280, 800)), (390, 800));
    let names: Vec<String> = specs().iter().map(|s| s["function"]["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(names, ["browser_open", "browser_click", "browser_type", "browser_look"]);
    assert!(names.iter().all(|n| is_tool(n)) && !is_tool("bash"));
}

/// Sert une page de connexion à deux écrans : le formulaire, puis l'accueil après l'envoi.
async fn serve_site() -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    const LOGIN: &str = r#"<!doctype html><title>Connexion</title><h1>Inventaire</h1>
        <form action="/home"><label>Nom <input name="who"></label>
        <label>Pièce <select name="room"><option>Salon</option><option>Cuisine</option></select></label>
        <button>Entrer</button></form><a href="/aide" target="_blank">Aide</a>"#;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = [0u8; 4096];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            let head = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
            let body = match path.split('?').next().unwrap_or("/") {
                "/home" => format!(
                    "<!doctype html><title>Accueil</title><p id=q>{}</p><button onclick=\"alert('ok'); document.title='Cliqué'\">Compter</button>",
                    path
                ),
                "/aide" => {
                    "<!doctype html><meta name=viewport content=\"width=device-width\"><title>Aide</title><p>Mode d'emploi</p>".to_string()
                }
                _ => LOGIN.to_string(),
            };
            let out = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(out.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });
    url
}

/// Avec un vrai navigateur (Chrome, Edge, Brave ou Chromium installé) : ouvrir, remplir, choisir
/// dans une liste, envoyer, cliquer malgré une boîte `alert`, suivre un lien `target=_blank`,
/// changer de taille, capturer. `cargo test real_browser -- --ignored --nocapture`
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn real_browser_fills_a_form_and_follows_the_pages() {
    let site = serve_site().await;
    let dir = crate::testing::temp_dir();
    let browsers = Browsers::default();
    let run = |tool: &'static str, args: Value| {
        let (browsers, dir) = (browsers.clone(), dir.clone());
        async move { browsers.run(&dir, &dir, "s1", tool, &args).await }
    };
    assert!(run("browser_look", json!({})).await.unwrap_err().to_string().contains("commence par browser_open"));

    let page = run("browser_open", json!({ "url": site })).await.unwrap();
    println!("{}\n", page.text);
    assert!(
        page.text.contains("Page: Connexion") && page.text.contains("[1] input text \"Nom\"") && page.text.contains("Inventaire"),
        "{}",
        page.text
    );
    let picture = page.picture.expect("pas de capture");
    let png = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, &picture.data).unwrap();
    assert_eq!(image::load_from_memory(&png).map(|i| (i.width(), i.height())).unwrap(), (1280, 800));

    run("browser_type", json!({ "target": "1", "text": "Andy" })).await.unwrap();
    let chosen = run("browser_type", json!({ "target": "Pièce", "text": "Cuisine" })).await.unwrap();
    assert!(chosen.text.contains("= \"Andy\"") && chosen.text.contains("= \"Cuisine\""), "{}", chosen.text);
    assert!(run("browser_type", json!({ "target": "Pièce", "text": "Grenier" })).await.unwrap_err().to_string().contains("pas d'option"));

    let home = run("browser_click", json!({ "target": "Entrer" })).await.unwrap();
    println!("{}\n", home.text);
    assert!(home.text.contains("Page: Accueil") && home.text.contains("who=Andy") && home.text.contains("room=Cuisine"), "{}", home.text);
    assert_eq!(browsers.current_url("s1").await.unwrap().split('?').next().unwrap(), format!("{site}/home"));
    // La boîte alert est acceptée toute seule, la page continue.
    let clicked = run("browser_click", json!({ "target": "button" })).await.unwrap();
    assert!(clicked.text.contains("Page: Cliqué"), "{}", clicked.text);
    assert!(run("browser_click", json!({ "target": "Introuvable" })).await.unwrap_err().to_string().contains("élément introuvable"));

    // Un lien target=_blank s'ouvre dans la page, pas dans un onglet qu'on ne verrait pas.
    run("browser_open", json!({ "url": site, "width": 390, "height": 844 })).await.unwrap();
    let help = run("browser_click", json!({ "target": "Aide" })).await.unwrap();
    assert!(help.text.contains("Page: Aide") && help.text.contains("Viewport: 390×844"), "{}", help.text);
    let wide = run("browser_look", json!({ "width": 800, "height": 600, "full_page": true })).await.unwrap();
    assert!(wide.text.contains("Viewport: 800×600") && wide.picture.is_some(), "{}", wide.text);

    // Au lancement de Willy, le navigateur d'un Willy en marche (celui-ci) n'est pas fermé.
    close_orphans(&dir).await;
    assert!(run("browser_look", json!({})).await.unwrap().text.contains("Page: Aide"));

    browsers.forget(&dir, "s1");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!profile_dir(&dir, "s1").exists() || std::fs::remove_dir_all(&dir).is_ok());
    std::fs::remove_dir_all(&dir).ok();
}

/// Un navigateur laissé ouvert par un Willy tué (personne ne tient le verrou de son profil) est
/// fermé au lancement suivant. `cargo test real_browser -- --ignored --nocapture`
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn real_browser_left_by_a_killed_willy_is_closed_at_startup() {
    let dir = crate::testing::temp_dir();
    let profile = profile_dir(&dir, "s1");
    std::fs::create_dir_all(&profile).unwrap();
    let mut orphan = std::process::Command::new(executable().expect("aucun navigateur"))
        .args(["--headless=new", "--remote-debugging-port=0", "--no-first-run", "about:blank"])
        .arg(format!("--user-data-dir={}", profile.display()))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let started = Instant::now();
    while read_port_file(&profile).is_none() && started.elapsed() < LAUNCH_TIMEOUT {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(read_port_file(&profile).is_some() && orphan.try_wait().unwrap().is_none());

    close_orphans(&dir).await;
    let closed = Instant::now();
    while orphan.try_wait().unwrap().is_none() && closed.elapsed() < Duration::from_secs(10) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let gone = orphan.try_wait().unwrap().is_some();
    orphan.kill().ok();
    assert!(gone, "le navigateur orphelin tourne toujours");
    std::fs::remove_dir_all(&dir).ok();
}
