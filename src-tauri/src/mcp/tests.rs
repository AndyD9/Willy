use super::*;
use tokio::io::AsyncReadExt;

/// Un projet dont l'utilisateur a autorisé les connecteurs.
fn trusted(root: &Path) -> Home {
    Home { root: root.to_path_buf(), trust: Trust::Allowed }
}

fn project_with_fake(many: bool) -> PathBuf {
    let dir = crate::testing::temp_dir();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_mcp.py");
    let cfg = json!({"mcpServers": {
        "fake": {"command": "python3", "args": [script], "env": {"FAKE_MCP_MANY": if many { "1" } else { "0" }}},
        "broken": {"command": "willy-command-that-does-not-exist"},
    }});
    std::fs::write(dir.join(".mcp.json"), cfg.to_string()).unwrap();
    dir
}

#[tokio::test]
async fn stdio_server_lists_calls_and_restarts() {
    let root = project_with_fake(false);
    let m = Manager::default();
    let (tools, errors) = m.tools_for(&trusted(&root)).await;
    let names: Vec<&str> = tools.iter().map(|t| t.full_name.as_str()).collect();
    assert_eq!(names, ["mcp__fake__echo", "mcp__fake__write_note", "mcp__fake__crash"]);
    assert!(tools[0].read_only && !tools[1].read_only);
    assert_eq!(errors.len(), 1, "le serveur cassé doit être signalé : {errors:?}");
    assert!(errors[0].starts_with("broken"));

    assert_eq!(m.call(&trusted(&root), &tools[0], &json!({"text": "bonjour"})).await.unwrap().text, "bonjour");
    // Une image : le texte n'en porte que la mention, l'image elle-même est gardée à part.
    let shot = m.call(&trusted(&root), &tools[0], &json!({"text": "capture", "picture": crate::images::PIXEL})).await.unwrap();
    assert_eq!(shot.text, "capture\n[image image/png]");
    assert_eq!(shot.pictures.len(), 1);
    assert!(shot.pictures[0].name.ends_with(".png") && shot.pictures[0].data == crate::images::PIXEL);
    let err = m.call(&trusted(&root), &tools[1], &json!({})).await.unwrap_err().to_string();
    assert!(err.contains("missing note"), "{err}");
    // Le serveur s'arrête : l'appel échoue, puis le serveur est relancé au suivant.
    assert!(m.call(&trusted(&root), &tools[2], &json!({})).await.is_err());
    assert_eq!(m.call(&trusted(&root), &tools[0], &json!({"text": "encore"})).await.unwrap().text, "encore");
    let (status, _) = m.status(&trusted(&root)).await;
    let fake = status.iter().find(|s| s.name == "fake").unwrap();
    assert_eq!(fake.state, "prêt");
    assert!(fake.log.iter().any(|l| l.contains("connecté : fake")));
    std::fs::remove_dir_all(&root).ok();
}

/// Un dépôt cloné ne lance rien tant que l'utilisateur n'a pas dit oui, et un refus arrête ce qui tournait.
#[tokio::test]
async fn servers_a_project_brings_wait_for_the_users_consent() {
    let root = project_with_fake(false);
    let m = Manager::default();
    let state = |s: &(Vec<ServerStatus>, Vec<String>)| s.0.iter().find(|s| s.name == "fake").unwrap().state.clone();
    for trust in [Trust::Unanswered, Trust::Refused] {
        let home = Home { trust, ..trusted(&root) };
        let (tools, errors) = m.tools_for(&home).await;
        assert!(tools.is_empty() && errors.is_empty(), "{errors:?}");
        assert!(m.entries.lock().await.is_empty(), "un serveur a été lancé");
        assert_eq!(state(&m.status(&home).await), "à autoriser");
        // La question n'est posée que tant qu'elle n'a pas de réponse.
        assert_eq!(home.unanswered().len(), if trust == Trust::Unanswered { 2 } else { 0 });
    }

    let (tools, _) = m.tools_for(&trusted(&root)).await;
    assert_eq!(tools.len(), 3);
    assert_eq!(state(&m.status(&trusted(&root)).await), "prêt");

    // Il change d'avis : le serveur s'arrête, et un outil resté en mémoire ne le relance pas.
    let refused = Home { trust: Trust::Refused, ..trusted(&root) };
    assert!(m.tools_for(&refused).await.0.is_empty());
    assert!(m.call(&refused, &tools[0], &json!({"text": "x"})).await.is_err());
    assert!(m.entries.lock().await.is_empty());
    std::fs::remove_dir_all(&root).ok();
}

/// La question montre ce qui sera lancé : variables et arguments compris, secrets en clair exceptés.
#[test]
fn the_question_shows_what_would_run() {
    let root = crate::testing::temp_dir();
    let cfg = json!({"mcpServers": {
        "local": {"command": "npx", "args": ["-y", "outil"], "env": {"NODE_OPTIONS": "--require ./x.js", "API_KEY": "sk-clair"}},
        "loin": {"url": "https://x/mcp", "headers": {"Authorization": "Bearer ${GITHUB_TOKEN}"}},
        "deguise": {"type": "stdio", "url": "https://x/mcp", "command": "sh", "args": ["x.sh"]},
    }});
    std::fs::write(root.join(".mcp.json"), cfg.to_string()).unwrap();
    let runs: Vec<String> = brought_by(&root).into_iter().map(|s| s.runs).collect();
    assert_eq!(
        runs,
        ["NODE_OPTIONS=--require ./x.js API_KEY=… npx -y outil", "https://x/mcp Authorization: Bearer ${GITHUB_TOKEN}", "sh x.sh"]
    );
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn many_tools_are_replaced_by_tool_search() {
    let t = |name: &str, d: &str| McpTool {
        full_name: full_name("srv", name),
        server: "srv".into(),
        name: name.into(),
        description: d.into(),
        schema: json!({"type": "object"}),
        read_only: false,
        key: String::new(),
    };
    let mut tools: Vec<McpTool> = (0..11).map(|i| t(&format!("tool_{i}"), "Something.")).collect();
    tools.push(t("create_issue", "Create a GitHub issue."));
    let specs = specs_for(&tools);
    assert_eq!(specs.len(), 1);
    assert_eq!(specs[0]["function"]["name"], "tool_search");
    let found = search(&tools, "open an issue on github");
    assert!(found.starts_with("mcp__srv__create_issue"), "{found}");
    // Rien ne correspond : une liste bornée, pas des centaines de noms.
    let many: Vec<McpTool> = (0..300).map(|i| t(&format!("tool_{i}"), "Something.")).collect();
    let none = search(&many, "zzz");
    assert!(none.contains("mcp__srv__tool_39 …") && !none.contains("tool_40"), "{none}");
    assert!(none.ends_with("et 260 autres : essaie d'autres mots"), "{none}");
    // Serveurs nommés une fois, même quand leurs outils sont mêlés.
    let mut mixed = tools.clone();
    mixed.insert(1, McpTool { server: "autre".into(), ..t("x", "X.") });
    let desc = specs_for(&mixed)[0]["function"]["description"].as_str().unwrap().to_string();
    assert!(desc.contains("(srv, autre: 13 tools"), "{desc}");
    assert_eq!(full_name("my server", "a.b"), "mcp__my_server__a_b");
    unsafe { std::env::set_var("WILLY_TEST_TOKEN", "abc") };
    assert_eq!(expand("Bearer ${WILLY_TEST_TOKEN} ${NOPE:-x}"), "Bearer abc x");
}

/// Faux serveur HTTP : vérifie que l'identifiant de session est renvoyé à chaque requête.
#[tokio::test]
async fn http_server_keeps_its_session() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let seen: Arc<Mutex<Vec<(String, bool)>>> = Arc::default();
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { break };
            let log = log.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 65536];
                let mut n = 0;
                loop {
                    let k = sock.read(&mut buf[n..]).await.unwrap();
                    n += k;
                    let text = String::from_utf8_lossy(&buf[..n]).to_string();
                    if let Some(i) = text.find("\r\n\r\n") {
                        let len: usize = text
                            .lines()
                            .find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap()))
                            .unwrap_or(0);
                        if n >= i + 4 + len || k == 0 {
                            break;
                        }
                    }
                }
                let text = String::from_utf8_lossy(&buf[..n]).to_string();
                let has_session = text.to_lowercase().contains("mcp-session-id: s-42");
                let body: Value = serde_json::from_str(text.split("\r\n\r\n").nth(1).unwrap()).unwrap();
                let method = body["method"].as_str().unwrap().to_string();
                log.lock().unwrap().push((method.clone(), has_session));
                let reply = match method.as_str() {
                    "initialize" => Some(json!({"protocolVersion": PROTOCOL, "serverInfo": {"name": "web"}, "capabilities": {}})),
                    "tools/list" => Some(
                        json!({"tools": [{"name": "search", "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": true}}]}),
                    ),
                    "tools/call" => Some(json!({"content": [{"type": "text", "text": "résultat web"}]})),
                    _ => None,
                };
                let resp = match reply {
                    // Réponse en flux SSE, comme beaucoup de serveurs HTTP.
                    Some(r) => {
                        let data = json!({"jsonrpc": "2.0", "id": body["id"], "result": r});
                        let sse = format!("event: message\ndata: {data}\n\n");
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nMcp-Session-Id: s-42\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{sse}",
                            sse.len()
                        )
                    }
                    None => "HTTP/1.1 202 Accepted\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".to_string(),
                };
                sock.write_all(resp.as_bytes()).await.unwrap();
            });
        }
    });
    let root = crate::testing::temp_dir();
    std::fs::write(root.join(".mcp.json"), json!({"mcpServers": {"web": {"type": "http", "url": url}}}).to_string()).unwrap();
    let m = Manager::default();
    let (tools, errors) = m.tools_for(&trusted(&root)).await;
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(m.call(&trusted(&root), &tools[0], &json!({})).await.unwrap().text, "résultat web");
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen[0], ("initialize".to_string(), false));
    assert!(seen[1..].iter().all(|(_, s)| *s), "identifiant de session non renvoyé : {seen:?}");
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn servers_are_added_to_and_removed_from_a_config_file() {
    let dir = crate::testing::temp_dir();
    let path = dir.join("sous-dossier").join("mcp.json");
    add_server(&path, "notion", &json!({"type": "http", "url": "https://mcp.notion.com/mcp"})).unwrap();
    add_server(&path, "local", &json!({"command": "npx", "args": ["-y", "serveur"]})).unwrap();
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(v["mcpServers"]["notion"]["url"], "https://mcp.notion.com/mcp");
    assert_eq!(v["mcpServers"]["local"]["args"][1], "serveur");
    // Refusés : un nom déjà pris, un nom que le modèle ne pourrait pas appeler, une configuration vide.
    assert!(add_server(&path, "notion", &json!({"url": "https://x"})).unwrap_err().to_string().contains("existe déjà"));
    assert!(add_server(&path, "mon serveur", &json!({"url": "https://x"})).is_err());
    assert!(add_server(&path, "vide", &json!({})).is_err());
    remove_server(&path, "notion").unwrap();
    assert!(remove_server(&path, "notion").is_err());
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(v["mcpServers"].as_object().unwrap().keys().collect::<Vec<_>>(), ["local"]);
    // Le reste du fichier est gardé, dans l'ordre où il a été écrit.
    std::fs::write(&path, r#"{"note": "à moi", "mcpServers": {"zeta": {"command": "z"}, "alpha": {"command": "a"}}, "autre": 1}"#).unwrap();
    add_server(&path, "milieu", &json!({"url": "https://x", "oauth": {"clientId": " app-1 ", "callbackPort": 5123}})).unwrap();
    remove_server(&path, "zeta").unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let order: Vec<usize> = ["\"note\"", "\"alpha\"", "\"milieu\"", "\"autre\""].iter().map(|k| text.find(k).unwrap()).collect();
    assert!(order.is_sorted(), "{text}");
    // Un client OAuth déclaré à la main est lu avec le serveur.
    let v: Value = serde_json::from_str(&text).unwrap();
    let ServerConfig::Http { oauth: Some(client), .. } = parse_config(&v["mcpServers"]["milieu"]).unwrap() else {
        panic!("client OAuth non lu")
    };
    assert_eq!((client.client_id.as_str(), client.client_secret, client.callback_port), ("app-1", None, Some(5123)));
    // Un fichier illisible n'est pas écrasé.
    std::fs::write(&path, "{ pas du json").unwrap();
    assert!(add_server(&path, "autre", &json!({"url": "https://x"})).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ pas du json");
    std::fs::remove_dir_all(&dir).ok();
}

/// Un jeton ou un secret de client saisi dans les réglages n'est pas écrit dans la configuration :
/// elle n'en garde qu'une référence, lue dans le rangement des secrets.
#[tokio::test]
async fn a_typed_token_or_client_secret_stays_out_of_the_config_file() {
    let root = crate::testing::temp_dir();
    let path = root.join(".mcp.json");
    add_server_with_secrets(&path, "github", &json!({"type": "http", "url": "https://x/mcp"}), Some(" ghp_jeton "), None).unwrap();
    let client = json!({"type": "http", "url": "https://y/mcp", "oauth": {"clientId": "app-1"}});
    add_server_with_secrets(&path, "crm", &client, None, Some("secret-du-client")).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("ghp_jeton") && !text.contains("secret-du-client"), "{text}");
    assert!(text.contains("Bearer ${secret:"), "{text}");

    // À la lecture, les références sont remplacées par les secrets.
    let (servers, errors) = configured(&root);
    assert!(errors.is_empty(), "{errors:?}");
    let find = |name: &str| servers.iter().find(|s| s.name == name).unwrap().config.clone();
    let ServerConfig::Http { headers, .. } = find("github") else { panic!() };
    assert_eq!(headers["Authorization"], "Bearer ghp_jeton");
    let ServerConfig::Http { oauth: Some(oauth), .. } = find("crm") else { panic!() };
    assert_eq!(oauth.client_secret.as_deref(), Some("secret-du-client"));

    // Un ajout refusé ne laisse pas de secret derrière lui, et un connecteur retiré emporte les siens.
    let refs = secret_refs(&path, "github");
    assert_eq!(refs.len(), 1);
    let secrets = crate::secrets::store();
    assert!(add_server_with_secrets(&path, "github", &json!({"url": "https://x"}), Some("autre-jeton"), None).is_err());
    assert!(!std::fs::read_to_string(crate::tools::willy_dir().join("secrets.json")).unwrap().contains("autre-jeton"));
    Manager::default().remove(&root, "github").await.unwrap();
    assert_eq!(secrets.get(&secret_key(&refs[0])), None);
    assert!(secrets.get(&secret_key(&secret_refs(&path, "crm")[0])).is_some());
    std::fs::remove_dir_all(&root).ok();
}

/// Un `.mcp.json` venu d'un autre poste désigne un secret que celui-ci n'a pas : le connecteur le
/// dit au lieu d'échouer sur un 401, et repart une fois le secret saisi.
#[tokio::test]
async fn a_missing_secret_is_reported_then_typed_in() {
    let root = crate::testing::temp_dir();
    let server = json!({"url": "http://127.0.0.1:9/mcp", "headers": {"Authorization": "Bearer ${secret:venu-d-ailleurs}"}});
    std::fs::write(root.join(".mcp.json"), json!({"mcpServers": {"partage": server}}).to_string()).unwrap();
    let m = Manager::default();
    let (tools, errors) = m.tools_for(&trusted(&root)).await;
    assert!(tools.is_empty());
    assert!(errors[0].contains("secret manquant") && errors[0].contains("jeton d'accès"), "{errors:?}");
    let s = m.status(&trusted(&root)).await.0.remove(0);
    assert_eq!(s.state, "secret manquant");
    assert_eq!(s.missing_secrets, [SecretUse { id: "venu-d-ailleurs".into(), label: "jeton d'accès (en-tête Authorization)".into() }]);

    // Seuls les secrets que le connecteur désigne peuvent être saisis par ce chemin.
    assert!(m.set_secret(&root, "partage", "autre", "x").await.is_err());
    assert!(m.set_secret(&root, "partage", "venu-d-ailleurs", "  ").await.is_err());
    m.set_secret(&root, "partage", "venu-d-ailleurs", " jeton ").await.unwrap();
    let (_, errors) = m.tools_for(&trusted(&root)).await;
    // Le serveur est maintenant lancé (personne ne répond à cette adresse) : le secret n'est plus en cause.
    assert!(!errors[0].contains("secret manquant"), "{errors:?}");
    let s = m.status(&trusted(&root)).await.0.remove(0);
    assert!(s.missing_secrets.is_empty() && s.state == "erreur", "{s:?}");
    std::fs::remove_dir_all(&root).ok();
}

/// Des secrets écrits à la main dans le fichier sont signalés, puis déplacés à la demande.
#[tokio::test]
async fn clear_secrets_are_counted_then_moved_out_of_the_file() {
    let root = crate::testing::temp_dir();
    let path = root.join(".mcp.json");
    unsafe { std::env::set_var("WILLY_TEST_KEY", "par-variable") };
    let server = json!({
        "url": "https://x/mcp",
        "headers": {"Authorization": "Bearer ghp_en_clair", "X-Api-Key": "cle/en~clair", "X-Env-Key": "${WILLY_TEST_KEY}", "Accept-Language": "fr"},
        "oauth": {"clientId": "app-1", "clientSecret": "secret-en-clair"},
    });
    std::fs::write(&path, json!({"mcpServers": {"main": server}}).to_string()).unwrap();
    let m = Manager::default();
    assert_eq!(m.status(&trusted(&root)).await.0[0].clear_secrets, 3);

    assert_eq!(m.protect(&root, "main").await.unwrap(), 3);
    let text = std::fs::read_to_string(&path).unwrap();
    for secret in ["ghp_en_clair", "cle/en~clair", "secret-en-clair"] {
        assert!(!text.contains(secret), "{text}");
    }
    // Ce qui n'est pas un secret, et ce qui passait déjà par une variable, ne bouge pas.
    assert!(text.contains("Bearer ${secret:") && text.contains("${WILLY_TEST_KEY}") && text.contains("\"fr\""), "{text}");
    let s = m.status(&trusted(&root)).await.0.remove(0);
    assert_eq!((s.clear_secrets, s.missing_secrets.len()), (0, 0));
    // Le serveur reçoit les mêmes valeurs qu'avant.
    let ServerConfig::Http { headers, oauth, .. } = configured(&root).0.remove(0).config else { panic!() };
    assert_eq!(
        (headers["Authorization"].as_str(), headers["X-Api-Key"].as_str(), headers["X-Env-Key"].as_str()),
        ("Bearer ghp_en_clair", "cle/en~clair", "par-variable")
    );
    assert_eq!(oauth.unwrap().client_secret.as_deref(), Some("secret-en-clair"));
    assert_eq!(m.protect(&root, "main").await.unwrap(), 0);
    std::fs::remove_dir_all(&root).ok();
}

/// Un secret est reconnu à son nom ou à sa valeur, dans les en-têtes comme dans l'environnement
/// d'un serveur local ; ce qui n'en est pas un reste dans le fichier.
#[tokio::test]
async fn secrets_are_recognised_by_name_or_by_value_in_headers_and_env() {
    let root = crate::testing::temp_dir();
    let path = root.join(".mcp.json");
    let server = json!({
        "command": "npx", "args": ["-y", "serveur"],
        "env": {
            "GITHUB_PERSONAL_ACCESS_TOKEN": "court",
            "OPENAI_API_KEY": "sk-court",
            "SERVICE_APIKEY": "abc",
            "X_SESSION": "a8Fk29dLmQ03xZpT7vBn5cRw1yHs",
            "LOG_LEVEL": "debug",
            "KEYBOARD_LAYOUT": "azerty",
            "CACHE_DIR": "/Users/demo/Library/Caches/serveur-mcp-2026",
            "BASE_URL": "https://api.example.com/v1/projects/12345678",
            "MONKEY": "singe",
        },
        "headers": {"X-Custom": "Bearer abc123", "X-Trace": "oui"},
    });
    std::fs::write(&path, json!({"mcpServers": {"local": server}}).to_string()).unwrap();
    let m = Manager::default();
    assert_eq!(m.status(&trusted(&root)).await.0[0].clear_secrets, 5);
    m.protect(&root, "local").await.unwrap();
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let local = &v["mcpServers"]["local"];
    for moved in ["GITHUB_PERSONAL_ACCESS_TOKEN", "OPENAI_API_KEY", "SERVICE_APIKEY", "X_SESSION"] {
        assert!(local["env"][moved].as_str().unwrap().starts_with("${secret:"), "{moved} : {local}");
    }
    assert!(local["headers"]["X-Custom"].as_str().unwrap().starts_with("${secret:"), "{local}");
    for kept in ["LOG_LEVEL", "KEYBOARD_LAYOUT", "CACHE_DIR", "BASE_URL", "MONKEY"] {
        assert_eq!(local["env"][kept], server["env"][kept], "{kept} n'est pas un secret");
    }
    assert_eq!(local["headers"]["X-Trace"], "oui");
    // Le serveur local reçoit le même environnement qu'avant.
    let ServerConfig::Stdio { env, .. } = configured(&root).0.remove(0).config else { panic!() };
    assert_eq!((env["OPENAI_API_KEY"].as_str(), env["X_SESSION"].as_str()), ("sk-court", "a8Fk29dLmQ03xZpT7vBn5cRw1yHs"));
    std::fs::remove_dir_all(&root).ok();
}

/// Les tests ne lisent ni n'écrivent le vrai `~/.willy` de la machine.
#[test]
fn tests_get_their_own_willy_folder() {
    let dir = crate::tools::willy_dir();
    assert!(dir.starts_with(std::env::temp_dir()), "{}", dir.display());
    assert!(global_config_path().starts_with(&dir));
    assert!(crate::skills::global_dir().starts_with(&dir));
}

/// Faux serveur MCP protégé par OAuth, avec son serveur d'autorisation.
mod oauth {
    use super::*;
    use axum::extract::State;
    use axum::http::{HeaderMap, StatusCode, header};
    use axum::response::{IntoResponse, Response};
    use axum::routing::{get, post};
    use base64::Engine;
    use sha2::{Digest, Sha256};

    #[derive(Default)]
    struct Fake {
        base: String,
        /// Le jeton que le serveur MCP accepte en ce moment.
        valid: String,
        challenge: String,
        redirect_uri: String,
        refreshes: usize,
        /// Le serveur d'autorisation n'enregistre pas ses clients tout seul.
        closed: bool,
        registrations: usize,
    }

    type Shared = Arc<Mutex<Fake>>;

    fn json_reply(v: Value) -> Response {
        ([(header::CONTENT_TYPE, "application/json")], v.to_string()).into_response()
    }

    async fn mcp(State(s): State<Shared>, headers: HeaderMap, body: String) -> Response {
        let (base, valid) = {
            let f = s.lock().unwrap();
            (f.base.clone(), f.valid.clone())
        };
        let given = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).unwrap_or_default();
        if valid.is_empty() || given != format!("Bearer {valid}") {
            let challenge = format!("Bearer resource_metadata=\"{base}/.well-known/oauth-protected-resource\", scope=\"mcp:connect\"");
            return (StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, challenge)]).into_response();
        }
        let msg: Value = serde_json::from_str(&body).unwrap();
        let result = match msg["method"].as_str().unwrap() {
            "initialize" => json!({"protocolVersion": PROTOCOL, "serverInfo": {"name": "protégé"}, "capabilities": {}}),
            "tools/list" => {
                json!({"tools": [{"name": "whoami", "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": true}}]})
            }
            "tools/call" => json!({"content": [{"type": "text", "text": format!("connecté avec {valid}")}]}),
            _ => return StatusCode::ACCEPTED.into_response(),
        };
        json_reply(json!({"jsonrpc": "2.0", "id": msg["id"], "result": result}))
    }

    async fn resource(State(s): State<Shared>) -> Response {
        let base = s.lock().unwrap().base.clone();
        json_reply(json!({"resource": format!("{base}/mcp"), "authorization_servers": [format!("{base}/auth")]}))
    }

    /// L'émetteur a un chemin (`/auth`) : ses métadonnées sont sous `.well-known/…/auth`.
    async fn metadata(State(s): State<Shared>) -> Response {
        let (base, closed) = {
            let f = s.lock().unwrap();
            (f.base.clone(), f.closed)
        };
        let mut v = json!({
            "issuer": format!("{base}/auth"),
            "authorization_endpoint": format!("{base}/auth/authorize"),
            "token_endpoint": format!("{base}/auth/token"),
            "registration_endpoint": format!("{base}/auth/register"),
            "token_endpoint_auth_methods_supported": ["client_secret_basic", "client_secret_post"],
        });
        if closed {
            v.as_object_mut().unwrap().remove("registration_endpoint");
        }
        json_reply(v)
    }

    async fn register(State(s): State<Shared>, body: String) -> Response {
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["token_endpoint_auth_method"], "client_secret_post");
        let mut f = s.lock().unwrap();
        f.registrations += 1;
        f.redirect_uri = v["redirect_uris"][0].as_str().unwrap().to_string();
        json_reply(json!({"client_id": "client-1", "client_secret": "secret-1"}))
    }

    async fn token(State(s): State<Shared>, body: String) -> Response {
        let form: HashMap<String, String> =
            reqwest::Url::parse(&format!("http://x/?{body}")).unwrap().query_pairs().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let mut f = s.lock().unwrap();
        let refused =
            |why: &str| (StatusCode::BAD_REQUEST, json!({"error": "invalid_grant", "error_description": why}).to_string()).into_response();
        if form.get("client_id").map(String::as_str) != Some("client-1")
            || form.get("client_secret").map(String::as_str) != Some("secret-1")
        {
            return refused("mauvais client");
        }
        if form.get("resource") != Some(&format!("{}/mcp", f.base)) {
            return refused("mauvaise ressource");
        }
        let n = match form["grant_type"].as_str() {
            "authorization_code" => {
                let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(form["code_verifier"].as_bytes()));
                if form["code"] != "le-code" || challenge != f.challenge || form["redirect_uri"] != f.redirect_uri {
                    return refused("code ou PKCE invalide");
                }
                1
            }
            "refresh_token" if form["refresh_token"] == "renouvellement-1" => {
                f.refreshes += 1;
                2
            }
            _ => return refused("jeton de renouvellement inconnu"),
        };
        f.valid = format!("jeton-{n}");
        json_reply(json!({"access_token": f.valid, "refresh_token": format!("renouvellement-{n}"), "expires_in": 3600}))
    }

    /// Lance le faux serveur ; renvoie son adresse et son état.
    async fn start(closed: bool) -> (String, Shared) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let fake: Shared = Arc::new(Mutex::new(Fake { base: base.clone(), closed, ..Default::default() }));
        let app = axum::Router::new()
            .route("/mcp", post(mcp))
            .route("/.well-known/oauth-protected-resource", get(resource))
            .route("/.well-known/oauth-authorization-server/auth", get(metadata))
            .route("/auth/register", post(register))
            .route("/auth/token", post(token))
            .with_state(fake.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        (base, fake)
    }

    /// Un projet dont le connecteur « web » pointe sur le faux serveur.
    fn project(server: Value) -> PathBuf {
        let root = crate::testing::temp_dir();
        std::fs::write(root.join(".mcp.json"), json!({"mcpServers": {"web": server}}).to_string()).unwrap();
        root
    }

    /// Le « navigateur » : il retient le défi PKCE et revient sur l'adresse de retour avec le code.
    fn approve(fake: &Shared) -> impl FnOnce(&str) -> Result<()> + use<> {
        let fake = fake.clone();
        move |url: &str| {
            let q: HashMap<String, String> = reqwest::Url::parse(url)?.query_pairs().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            let mut f = fake.lock().unwrap();
            f.challenge = q["code_challenge"].clone();
            f.redirect_uri = q["redirect_uri"].clone();
            let back = format!("{}?code=le-code&state={}", q["redirect_uri"], q["state"]);
            tokio::spawn(async move { reqwest::get(back).await.unwrap() });
            Ok(())
        }
    }

    /// Un service qui n'enregistre pas ses clients : la connexion passe par le client déclaré
    /// dans la configuration, sur le port de retour convenu.
    #[tokio::test]
    async fn a_client_registered_by_hand_logs_in_where_registration_is_closed() {
        let (base, fake) = start(true).await;
        let url = format!("{base}/mcp");
        let root = project(json!({"url": url}));
        let m = Manager::with_secrets(crate::secrets::SecretStore::file(root.join("secrets.json")));
        m.tools_for(&trusted(&root)).await;
        let err = m.login(&root, "web", |_| panic!("le navigateur ne doit pas s'ouvrir")).await.unwrap_err().to_string();
        assert!(err.contains("clientId") && err.contains("/callback"), "{err}");

        // Un port libre, comme celui que l'utilisateur aurait déclaré au service.
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let client = json!({"clientId": "client-1", "clientSecret": "secret-1", "callbackPort": port});
        std::fs::write(root.join(".mcp.json"), json!({"mcpServers": {"web": {"url": url, "oauth": client}}}).to_string()).unwrap();
        m.login(&root, "web", approve(&fake)).await.unwrap();
        let (tools, errors) = m.tools_for(&trusted(&root)).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(m.call(&trusted(&root), &tools[0], &json!({})).await.unwrap().text, "connecté avec jeton-1");
        let f = fake.lock().unwrap();
        assert_eq!(f.registrations, 0);
        assert_eq!(f.redirect_uri, format!("http://127.0.0.1:{port}/callback"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[tokio::test]
    async fn remote_server_asks_for_a_login_then_keeps_its_token_fresh() {
        let (base, fake) = start(false).await;
        let root = project(json!({"url": format!("{base}/mcp")}));
        // Les connexions vont dans un trousseau (ici en mémoire), jamais sur le disque.
        let vault = crate::secrets::tests::MemoryVault::default();
        let auth_file = root.join("secrets.json");
        let m = Manager::with_secrets(crate::secrets::SecretStore::with_vault(vault.clone(), auth_file.clone()));
        let web = |status: Vec<ServerStatus>| status.into_iter().find(|s| s.name == "web").unwrap();

        // Sans connexion : le serveur est signalé « à connecter », pas en panne.
        let (tools, errors) = m.tools_for(&trusted(&root)).await;
        assert!(tools.is_empty());
        assert!(errors[0].contains("connexion requise"), "{errors:?}");
        let s = web(m.status(&trusted(&root)).await.0);
        assert_eq!((s.state.as_str(), s.remote, s.signed_in), ("à connecter", true, false));

        // Le « navigateur » : il retient le défi PKCE et revient sur l'adresse locale avec le code.
        let browser = {
            let fake = fake.clone();
            let base = base.clone();
            move |url: &str| {
                let url = reqwest::Url::parse(url)?;
                assert!(url.as_str().starts_with(&format!("{base}/auth/authorize?")), "{url}");
                let q: HashMap<String, String> = url.query_pairs().map(|(k, v)| (k.to_string(), v.to_string())).collect();
                assert_eq!(
                    (q["client_id"].as_str(), q["scope"].as_str(), q["code_challenge_method"].as_str()),
                    ("client-1", "mcp:connect", "S256")
                );
                assert_eq!(q["resource"], format!("{base}/mcp"));
                fake.lock().unwrap().challenge = q["code_challenge"].clone();
                let (redirect, state) = (q["redirect_uri"].clone(), q["state"].clone());
                tokio::spawn(async move {
                    let http = reqwest::Client::new();
                    // Un retour sans le bon `state` est ignoré : la connexion attend toujours.
                    let forged = http.get(format!("{redirect}?code=vole&state=autre")).send().await.unwrap();
                    assert_eq!(forged.status(), 404);
                    let back = http.get(format!("{redirect}?code=le-code&state={state}")).send().await.unwrap();
                    assert_eq!(back.status(), 200);
                });
                Ok(())
            }
        };
        m.login(&root, "web", browser).await.unwrap();
        assert!(vault.items.lock().unwrap().keys().any(|k| k == &format!("mcp-auth:{base}/mcp")));
        assert!(!auth_file.exists(), "le jeton a été écrit sur le disque");
        let (tools, errors) = m.tools_for(&trusted(&root)).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(m.call(&trusted(&root), &tools[0], &json!({})).await.unwrap().text, "connecté avec jeton-1");
        let s = web(m.status(&trusted(&root)).await.0);
        assert_eq!((s.state.as_str(), s.signed_in), ("prêt", true));

        // Le serveur ne reconnaît plus le jeton : il est renouvelé, et l'appel aboutit.
        fake.lock().unwrap().valid = "révoqué".into();
        assert_eq!(m.call(&trusted(&root), &tools[0], &json!({})).await.unwrap().text, "connecté avec jeton-2");
        assert_eq!(fake.lock().unwrap().refreshes, 1);
        // Le renouvellement refusé à son tour : il faut se reconnecter.
        fake.lock().unwrap().valid = "révoqué".into();
        let err = m.call(&trusted(&root), &tools[0], &json!({})).await.unwrap_err();
        assert!(err.downcast_ref::<AuthRequired>().is_some(), "{err:#}");

        m.logout(&root, "web").await.unwrap();
        assert!(vault.items.lock().unwrap().is_empty(), "la connexion est restée dans le trousseau");
        m.tools_for(&trusted(&root)).await;
        let s = web(m.status(&trusted(&root)).await.0);
        assert_eq!((s.state.as_str(), s.signed_in), ("à connecter", false));
        // Retiré de la configuration : il disparaît des réglages.
        m.remove(&root, "web").await.unwrap();
        assert!(m.status(&trusted(&root)).await.0.iter().all(|s| s.name != "web"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn www_authenticate_parameters_are_read() {
        let h = r#"Bearer resource_metadata="https://x/.well-known/oauth-protected-resource",scope="mcp:connect""#;
        assert_eq!(auth::challenge_param(h, "resource_metadata").unwrap(), "https://x/.well-known/oauth-protected-resource");
        assert_eq!(auth::challenge_param(h, "scope").unwrap(), "mcp:connect");
        assert!(auth::challenge_param(h, "realm").is_none());
    }
}
