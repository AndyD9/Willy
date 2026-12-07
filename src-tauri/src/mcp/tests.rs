use super::*;
use tokio::io::AsyncReadExt;

fn project_with_fake(many: bool) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("willy-mcp-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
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
    let (tools, errors) = m.tools_for(&root).await;
    let names: Vec<&str> = tools.iter().map(|t| t.full_name.as_str()).collect();
    assert_eq!(names, ["mcp__fake__echo", "mcp__fake__write_note", "mcp__fake__crash"]);
    assert!(tools[0].read_only && !tools[1].read_only);
    assert_eq!(errors.len(), 1, "le serveur cassé doit être signalé : {errors:?}");
    assert!(errors[0].starts_with("broken"));

    assert_eq!(m.call(&root, &tools[0], &json!({"text": "bonjour"})).await.unwrap(), "bonjour");
    let err = m.call(&root, &tools[1], &json!({})).await.unwrap_err().to_string();
    assert!(err.contains("missing note"), "{err}");
    // Le serveur s'arrête : l'appel échoue, puis le serveur est relancé au suivant.
    assert!(m.call(&root, &tools[2], &json!({})).await.is_err());
    assert_eq!(m.call(&root, &tools[0], &json!({"text": "encore"})).await.unwrap(), "encore");
    let (status, _) = m.status(&root).await;
    let fake = status.iter().find(|s| s.name == "fake").unwrap();
    assert_eq!(fake.state, "prêt");
    assert!(fake.log.iter().any(|l| l.contains("connecté : fake")));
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
                        let len: usize = text.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap())).unwrap_or(0);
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
                    "tools/list" => Some(json!({"tools": [{"name": "search", "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": true}}]})),
                    "tools/call" => Some(json!({"content": [{"type": "text", "text": "résultat web"}]})),
                    _ => None,
                };
                let resp = match reply {
                    // Réponse en flux SSE, comme beaucoup de serveurs HTTP.
                    Some(r) => {
                        let data = json!({"jsonrpc": "2.0", "id": body["id"], "result": r});
                        let sse = format!("event: message\ndata: {data}\n\n");
                        format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nMcp-Session-Id: s-42\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{sse}", sse.len())
                    }
                    None => "HTTP/1.1 202 Accepted\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".to_string(),
                };
                sock.write_all(resp.as_bytes()).await.unwrap();
            });
        }
    });
    let root = std::env::temp_dir().join(format!("willy-mcp-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(".mcp.json"), json!({"mcpServers": {"web": {"type": "http", "url": url}}}).to_string()).unwrap();
    let m = Manager::default();
    let (tools, errors) = m.tools_for(&root).await;
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(m.call(&root, &tools[0], &json!({})).await.unwrap(), "résultat web");
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen[0], ("initialize".to_string(), false));
    assert!(seen[1..].iter().all(|(_, s)| *s), "identifiant de session non renvoyé : {seen:?}");
    std::fs::remove_dir_all(&root).ok();
}
