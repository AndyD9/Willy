use super::*;
use std::sync::Arc;

fn project() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("willy-canvas-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn read(root: &Path, rel: &str) -> String {
    std::fs::read_to_string(root.join(rel)).unwrap()
}

#[test]
fn a_new_frame_is_a_page_that_loads_the_shared_styles() {
    let root = project();
    let (canvas, frame) =
        put_frame(&root, &json!({ "id": "Login", "title": "Connexion", "html": "<main>Bonjour</main>", "width": 390, "height": "844" })).unwrap();
    assert_eq!(canvas, "main");
    assert_eq!(frame, Frame { id: "login".into(), title: "Connexion".into(), x: 0, y: 0, width: 390, height: 844 });
    let html = read(&root, "design/main/login.html");
    assert!(html.starts_with("<!DOCTYPE html>") && html.contains("<link rel=\"stylesheet\" href=\"styles.css\">"), "{html}");
    assert!(html.contains("<title>Connexion</title>") && html.contains("<main>Bonjour</main>"), "{html}");
    let layout: Value = serde_json::from_str(&read(&root, "design/main/canvas.json")).unwrap();
    assert_eq!(layout["frames"][0]["id"], "login");
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn new_frames_go_to_the_right_and_updates_keep_what_is_not_given() {
    let root = project();
    put_frame(&root, &json!({ "id": "a", "html": "<p>a</p>", "width": 390 })).unwrap();
    let (_, b) = put_frame(&root, &json!({ "id": "b", "html": "<p>b</p>" })).unwrap();
    assert_eq!((b.x, b.y, b.width, b.height), (390 + GAP, 0, DEFAULT_SIZE.0, DEFAULT_SIZE.1));
    // Déplacer sans html : le fichier ne change pas.
    let (_, moved) = put_frame(&root, &json!({ "id": "a", "x": -50, "y": 1200 })).unwrap();
    assert_eq!((moved.x, moved.y, moved.width, moved.title.as_str()), (-50, 1200, 390, "a"));
    assert!(read(&root, "design/main/a.html").contains("<p>a</p>"));
    // Une page complète est gardée telle quelle.
    let full = "<!doctype html><html><body>tout</body></html>";
    put_frame(&root, &json!({ "id": "a", "html": full })).unwrap();
    assert_eq!(read(&root, "design/main/a.html"), full);
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn a_new_frame_needs_its_html_and_sizes_stay_in_bounds() {
    let root = project();
    let err = put_frame(&root, &json!({ "id": "vide" })).unwrap_err().to_string();
    assert!(err.contains("donne son html"), "{err}");
    let err = put_frame(&root, &json!({ "html": "<p/>" })).unwrap_err().to_string();
    assert!(err.contains("id"), "{err}");
    let (_, f) = put_frame(&root, &json!({ "id": "x", "html": "<p/>", "width": 5, "height": 999_999, "x": i64::MAX })).unwrap();
    assert_eq!((f.width, f.height, f.x), (*WIDTH.start(), *HEIGHT.end(), *POSITION.end()));
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn frames_are_listed_moved_and_removed() {
    let root = project();
    put_frame(&root, &json!({ "canvas": "Onboarding", "id": "step-1", "html": "<p>1</p>" })).unwrap();
    put_frame(&root, &json!({ "canvas": "onboarding", "id": "step-2", "html": "<p>2</p>" })).unwrap();
    put_frame(&root, &json!({ "id": "home", "html": "<p>h</p>" })).unwrap();
    std::fs::create_dir_all(root.join("design/assets")).unwrap(); // un dossier sans canvas.json n'est pas un canevas
    let list = list(&root);
    assert_eq!(list.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["main", "onboarding"]);
    assert_eq!(list[1].frames.len(), 2);
    assert!(list[1].frames.iter().all(|f| f.version > 0));

    place_frame(&root, "onboarding", "step-2", &Placement { x: 10, y: 20, width: 300, height: 50 }).unwrap();
    let (_, f) = frame_of(&root, &json!({ "canvas": "onboarding", "id": "step-2" })).unwrap();
    assert_eq!((f.x, f.y, f.width, f.height), (10, 20, 300, *HEIGHT.start()));

    remove_frame(&root, &json!({ "canvas": "onboarding", "id": "step-1" })).unwrap();
    assert!(!root.join("design/onboarding/step-1.html").exists());
    assert!(remove_frame(&root, &json!({ "canvas": "onboarding", "id": "step-1" })).is_err());
    assert!(is_design_path(&root, &root.join("design/onboarding/step-2.html")));
    assert!(!is_design_path(&root, &root.join("src/main.rs")));
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn only_files_inside_the_design_folder_are_served() {
    let root = project();
    let design = root.join(DIR);
    std::fs::create_dir_all(design.join("main")).unwrap();
    std::fs::write(design.join("main/a.html"), "a").unwrap();
    std::fs::write(root.join("secret.txt"), "non").unwrap();
    assert!(server::resolve(&design, "main/a.html").is_some());
    assert!(server::resolve(&design, "../secret.txt").is_none());
    assert!(server::resolve(&design, "/etc/hosts").is_none());
    assert!(server::resolve(&design, "").is_none());
    assert!(server::resolve(&design, "main").is_none(), "un dossier n'est pas servi");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("secret.txt"), design.join("main/lien.txt")).unwrap();
        assert!(server::resolve(&design, "main/lien.txt").is_none(), "un lien ne sort pas du dossier");
    }
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn frames_are_served_to_the_session_with_their_styles() {
    let root = project();
    let store = crate::store::Store::open(&root.join("t.db")).unwrap();
    let project = store.add_project(root.to_str().unwrap()).unwrap();
    let session = store.create_session(&project.id).unwrap();
    let state = Arc::new(crate::state::AppState::new(store, root.clone()));
    put_frame(&root, &json!({ "id": "home", "html": "<h1>Accueil</h1>" })).unwrap();
    std::fs::write(root.join("design/main/styles.css"), "h1 { color: red }").unwrap();

    let url = state.designs.frame_url(&state, &session.id, "main", "home").await.unwrap();
    assert!(url.starts_with("http://127.0.0.1:"), "{url}");
    let page = reqwest::get(&url).await.unwrap();
    assert_eq!(page.headers()["content-type"], "text/html; charset=utf-8");
    let text = page.text().await.unwrap();
    assert!(text.contains("<h1>Accueil</h1>") && !text.contains(server::INSPECT_ID));
    let inspected = reqwest::get(format!("{url}?v=3&inspect=1")).await.unwrap().text().await.unwrap();
    assert!(inspected.contains(server::INSPECT_ID), "script de retouche sur demande");
    let css = reqwest::get(url.replace("home.html", "styles.css")).await.unwrap();
    assert_eq!(css.headers()["content-type"], "text/css; charset=utf-8");

    let base = state.designs.base(&state).await.unwrap();
    let wrong_token = format!("{}/nope/{}/main/home.html", base.rsplit_once('/').unwrap().0, session.id);
    assert_eq!(reqwest::get(&wrong_token).await.unwrap().status(), 404);
    assert_eq!(reqwest::get(url.replace(&session.id, "inconnue")).await.unwrap().status(), 404);
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn the_retouch_script_is_added_only_where_asked_and_never_saved() {
    let page = "<!DOCTYPE html><html><body><p>a</p></BODY></html>";
    let with = server::with_inspector(page);
    assert!(with.contains(&format!("<script id=\"{}\">", server::INSPECT_ID)));
    assert!(with.find(server::INSPECT_ID).unwrap() < with.find("</BODY>").unwrap(), "avant la fin du body");
    assert!(server::with_inspector("<p>sans body</p>").ends_with("</script>"));

    let root = project();
    put_frame(&root, &json!({ "id": "home", "html": "<p>a</p>" })).unwrap();
    let base = version(&frame_path(&root, "main", "home"));
    let page = "<!DOCTYPE html>\n<html><body><p style=\"color: red\">a</p></body></html>\n";
    let saved = save_retouched(&root, "main", "home", page, base).unwrap();
    assert!(saved >= base);
    assert!(read(&root, "design/main/home.html").contains("color: red"));
    assert!(save_retouched(&root, "main", "home", &with, saved).is_err(), "jamais avec le script");
    assert!(save_retouched(&root, "main", "absent", "<p/>", saved).is_err());
    assert!(save_retouched(&root, "main", "home", &"x".repeat(SAVED_MAX + 1), saved).is_err());
    // L'agent a réécrit le cadre pendant la retouche : elle ne l'écrase pas.
    assert!(save_retouched(&root, "main", "home", "<p>vieux</p>", saved.wrapping_sub(1)).is_err());
    assert!(read(&root, "design/main/home.html").contains("color: red"));
    std::fs::remove_dir_all(&root).ok();
}
