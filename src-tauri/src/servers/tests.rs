use super::*;

// Les tests qui lancent un vrai serveur ne tournent que sous Unix : leurs aides aussi.
#[cfg(unix)]
fn data_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("willy-servers-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(unix)]
fn quiet() -> Notify {
    Arc::new(|| {})
}

#[test]
fn names_fit_in_a_file_name() {
    assert_eq!(clean_name(None), "dev");
    assert_eq!(clean_name(Some("  ")), "dev");
    assert_eq!(clean_name(Some("Front End/../x")), "front-end----x");
    assert_eq!(clean_name(Some("api_2")), "api_2");
    assert_eq!(clean_name(Some(&"a".repeat(80))).len(), 40);
}

#[test]
fn finds_the_local_address_in_common_outputs() {
    assert_eq!(find_url("  ➜  Local:   http://localhost:5173/").as_deref(), Some("http://localhost:5173/"));
    assert_eq!(find_url("- Local:        http://localhost:3000").as_deref(), Some("http://localhost:3000"));
    assert_eq!(
        find_url("Serving HTTP on 0.0.0.0 port 8000 (http://0.0.0.0:8000/) ...").as_deref(),
        Some("http://localhost:8000/")
    );
    assert_eq!(find_url("Serving HTTP on :: port 8000 (http://[::]:8000/) ...").as_deref(), Some("http://localhost:8000/"));
    assert_eq!(find_url("Listening on http://127.0.0.1:8080.").as_deref(), Some("http://127.0.0.1:8080"));
    assert_eq!(find_url("  ➜  Network: http://192.168.1.12:5173/"), None, "seulement ce poste");
    assert_eq!(find_url("docs at https://vitejs.dev/config"), None);
}

#[test]
fn output_lines_read_like_a_terminal() {
    assert_eq!(clean_line("\x1b[32m➜\x1b[39m  \x1b[1mLocal\x1b[22m:   http://localhost:5173/\n"), "➜  Local:   http://localhost:5173/");
    assert_eq!(clean_line("10%\r50%\r100% done\r\n"), "100% done");
    assert_eq!(clean_line("   \n"), "");
}

#[test]
fn ports_come_from_the_address() {
    assert_eq!(url_port("http://localhost:5173/"), Some(5173));
    assert_eq!(url_port("http://localhost/"), Some(80));
    assert_eq!(url_port("https://app.localhost"), Some(443));
    assert_eq!(url_port("http://[::1]:9000/x"), Some(9000));
}

/// Les tests qui lancent un vrai serveur ont besoin de python3 (présent sur macOS et Linux).
#[cfg(unix)]
fn python() -> bool {
    std::process::Command::new("python3").arg("--version").output().is_ok_and(|o| o.status.success())
}

#[cfg(unix)]
fn alive(pid: u32) -> bool {
    // SAFETY : le signal 0 ne fait que vérifier que le processus existe.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

#[cfg(unix)]
#[tokio::test]
async fn a_server_serves_its_address_then_stops_with_everything_it_launched() {
    if !python() {
        return;
    }
    let (servers, data, root) = (Servers::default(), data_dir(), std::env::temp_dir());
    let command = "sleep 300 & echo \"child $!\"; exec python3 -u -m http.server 0 --bind 127.0.0.1";
    let text = servers
        .start(&data, &root, "s", &json!({ "command": command, "name": "web" }), &CancellationToken::new(), quiet())
        .await
        .unwrap();
    let info = servers.list("s").remove(0);
    let url = info.url.clone().expect("adresse trouvée");
    assert!(text.contains(&url) && url.starts_with("http://127.0.0.1:"), "{text}");
    assert_eq!(info.exit, None);
    let body = reqwest::get(&url).await.unwrap().text().await.unwrap();
    assert!(body.contains("Directory listing"), "{body}");
    assert_eq!(std::fs::read_dir(data.join("servers")).unwrap().count(), 1, "sa fiche est écrite");

    let logs = servers.logs("s", &json!({ "name": "web" })).unwrap();
    let child: u32 = logs.lines().find_map(|l| l.strip_prefix("child ")).unwrap().trim().parse().unwrap();
    assert!(alive(child));

    servers.stop("s", "web", &quiet()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!alive(child), "ce que le serveur a lancé s'arrête avec lui");
    assert!(servers.list("s").is_empty());
    assert_eq!(std::fs::read_dir(data.join("servers")).unwrap().count(), 0, "sa fiche est retirée");
    assert!(reqwest::get(&url).await.is_err());
    std::fs::remove_dir_all(&data).ok();
}

#[cfg(unix)]
#[tokio::test]
async fn a_server_that_stops_at_once_says_why_and_keeps_its_output() {
    let (servers, data) = (Servers::default(), data_dir());
    let args = json!({ "command": "echo boom; exit 3" });
    let err = servers.start(&data, &data, "s", &args, &CancellationToken::new(), quiet()).await.unwrap_err().to_string();
    assert!(err.contains("code de sortie 3") && err.contains("boom"), "{err}");
    let list = servers.logs("s", &json!({})).unwrap();
    assert!(list.contains("dev · stopped (code de sortie 3)"), "{list}");
    // Relancer sous le même nom remplace l'ancien.
    let again = json!({ "command": "sleep 30", "wait_secs": 1 });
    let text = servers.start(&data, &data, "s", &again, &CancellationToken::new(), quiet()).await.unwrap();
    assert!(text.contains("still starting"), "{text}");
    assert_eq!(servers.list("s").len(), 1);
    servers.forget("s");
    assert!(servers.list("s").is_empty());
    std::fs::remove_dir_all(&data).ok();
}

#[cfg(unix)]
#[tokio::test]
async fn a_taken_port_is_refused_before_launching() {
    let (servers, data) = (Servers::default(), data_dir());
    let busy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = busy.local_addr().unwrap().port();
    let args = json!({ "command": "sleep 30", "port": port.to_string() });
    let err = servers.start(&data, &data, "s", &args, &CancellationToken::new(), quiet()).await.unwrap_err().to_string();
    assert!(err.contains("déjà pris"), "{err}");
    assert!(servers.list("s").is_empty(), "rien n'a été lancé");
    std::fs::remove_dir_all(&data).ok();
}

#[cfg(unix)]
#[tokio::test]
async fn a_server_left_by_a_killed_willy_is_stopped_at_the_next_launch() {
    let data = data_dir();
    use std::os::unix::process::CommandExt as _;
    // Dans son propre groupe, comme un vrai serveur.
    let mut child = std::process::Command::new("sleep").arg("300").process_group(0).spawn().unwrap();
    let pid = child.id();
    let started = process::started_at(pid).unwrap();
    std::fs::create_dir_all(records_dir(&data)).unwrap();
    let record = records_dir(&data).join("s-dev.json");
    std::fs::write(&record, json!({ "pid": pid, "started": started }).to_string()).unwrap();
    // Une fiche verrouillée appartient à un Willy en marche.
    let held = std::fs::File::open(&record).unwrap();
    held.lock().unwrap();
    close_orphans(&data);
    assert!(record.exists() && child.try_wait().unwrap().is_none());
    drop(held);
    // Un autre test qui lance un processus au même moment duplique un instant nos descripteurs
    // (entre fork et exec) : le verrou peut survivre quelques millisecondes à `drop`.
    for _ in 0..40 {
        close_orphans(&data);
        if !record.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!record.exists());
    let status = child.wait().unwrap();
    assert!(!status.success(), "le serveur laissé est arrêté");
    std::fs::remove_dir_all(&data).ok();
}
