//! Navigateur intégré : Willy pilote, sans fenêtre, le Chrome, Edge, Brave ou Chromium déjà
//! installé sur le poste, par son protocole DevTools (CDP). Rien à installer : ni Node, ni
//! connecteur.
//!
//! Un navigateur par session, avec son profil à lui dans le dossier de données (aucun cookie de
//! l'utilisateur), lancé au premier outil `browser_*` et fermé avec la session, à la fermeture de
//! l'app ou après un temps sans usage. Si Willy est tué sans pouvoir le fermer, il l'est au
//! lancement suivant (`close_orphans`). Chaque outil rend l'état de la page en texte (éléments
//! cliquables numérotés, texte visible) et une capture : un modèle qui lit les images la regarde,
//! les autres travaillent sur le texte.

use crate::images::Picture;
use anyhow::{Context, Result, anyhow, bail};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use tokio_tungstenite::tungstenite::Message as Frame;

mod page;
mod specs;
#[cfg(test)]
mod tests;

use page::{FOCUS_JS, LOCATE_JS, MAX_ELEMENTS, SNAPSHOT_JS, describe};
pub use specs::{available, executable, is_local, is_tool, specs, target_url};

/// Taille de la page par défaut, et bornes de ce que le modèle peut demander.
const DEFAULT_SIZE: (u32, u32) = (1280, 800);
const WIDTH: std::ops::RangeInclusive<u32> = 320..=2560;
const HEIGHT: std::ops::RangeInclusive<u32> = 320..=2000;
/// En dessous de cette largeur, la page est rendue comme sur un téléphone.
const MOBILE_BELOW: u32 = 600;
/// Hauteur maximale d'une capture de page entière.
const FULL_PAGE_MAX: f64 = 6000.0;
/// Délai d'une commande, du lancement, et du chargement d'une page.
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(20);
const LOAD_TIMEOUT: Duration = Duration::from_secs(15);
/// Laissé à la page pour finir de se dessiner après un chargement ou une action.
const SETTLE: Duration = Duration::from_millis(400);
/// Un navigateur sans usage depuis ce temps est fermé ; il se relance au prochain outil.
const IDLE: Duration = Duration::from_secs(600);

/// Ce qu'un outil du navigateur a rendu : l'état de la page en texte, et sa capture.
#[derive(Debug)]
pub struct Shot {
    pub text: String,
    pub picture: Option<Picture>,
}

/// Connexion au protocole DevTools d'une page : une commande à la fois, on attend sa réponse.
struct Cdp {
    ws: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    next: u64,
    /// Plus de réponse à attendre de lui : fermé, coupé, ou figé.
    dead: bool,
}

impl Cdp {
    async fn connect(url: &str) -> Result<Cdp> {
        // Une capture de page entière dépasse la taille de message par défaut.
        let config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default().max_message_size(None).max_frame_size(None);
        let (ws, _) =
            tokio_tungstenite::connect_async_with_config(url, Some(config), false).await.context("connexion au navigateur impossible")?;
        Ok(Cdp { ws, next: 0, dead: false })
    }

    async fn send(&mut self, method: &str, params: Value) -> Result<u64> {
        self.next += 1;
        let frame = json!({ "id": self.next, "method": method, "params": params }).to_string();
        let sent = self.ws.send(Frame::text(frame)).await;
        self.dead |= sent.is_err();
        sent.context("le navigateur ne répond plus")?;
        Ok(self.next)
    }

    async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.send(method, params).await?;
        let reply = async {
            loop {
                let Some(Ok(frame)) = self.ws.next().await else {
                    self.dead = true;
                    bail!("le navigateur s'est fermé");
                };
                let Ok(text) = frame.to_text() else { continue };
                let Ok(v) = serde_json::from_str::<Value>(text) else { continue };
                if v["id"].as_u64() == Some(id) {
                    if let Some(message) = v["error"]["message"].as_str() {
                        bail!("{method} : {message}");
                    }
                    return Ok(v["result"].clone());
                }
                // Une boîte alert/confirm bloque la page tant qu'on n'y répond pas : on l'accepte.
                if v["method"] == "Page.javascriptDialogOpening" {
                    self.send("Page.handleJavaScriptDialog", json!({ "accept": true })).await?;
                }
            }
        };
        match tokio::time::timeout(CALL_TIMEOUT, reply).await {
            Ok(answer) => answer,
            Err(_) => {
                self.dead = true;
                bail!("le navigateur n'a pas répondu à {method} en {} s", CALL_TIMEOUT.as_secs())
            }
        }
    }

    /// Évalue du JavaScript dans la page et rend sa valeur.
    async fn eval(&mut self, expression: &str) -> Result<Value> {
        let r = self.call("Runtime.evaluate", json!({ "expression": expression, "returnByValue": true, "awaitPromise": true })).await?;
        if let Some(details) = r.get("exceptionDetails") {
            bail!("erreur dans la page : {}", details["exception"]["description"].as_str().or(details["text"].as_str()).unwrap_or("?"));
        }
        Ok(r["result"]["value"].clone())
    }
}

/// Le navigateur d'une session et sa page.
struct Session {
    cdp: Cdp,
    /// Tué avec la session (`kill_on_drop`).
    _child: tokio::process::Child,
    /// Verrou du profil, tenu tant que ce Willy s'en sert (voir `claim`).
    _lock: std::fs::File,
    size: (u32, u32),
    url: String,
    used: Instant,
}

/// Les navigateurs ouverts, un par session.
#[derive(Default, Clone)]
pub struct Browsers {
    open: Arc<Mutex<HashMap<String, Arc<Mutex<Session>>>>>,
}

fn profile_dir(data_dir: &Path, session_id: &str) -> PathBuf {
    data_dir.join("browser").join(session_id)
}

/// Port et chemin DevTools écrits par le navigateur dans son profil, une fois prêt.
fn read_port_file(profile: &Path) -> Option<(u16, String)> {
    let text = std::fs::read_to_string(profile.join("DevToolsActivePort")).ok()?;
    let mut lines = text.lines();
    Some((lines.next()?.trim().parse().ok()?, lines.next()?.trim().to_string()))
}

/// Prend le profil pour ce Willy : un verrou sur un fichier, que le système relâche si Willy
/// s'arrête, même tué. None si un autre Willy en marche s'en sert.
fn claim(profile: &Path) -> Option<std::fs::File> {
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(profile.join("willy.lock")).ok()?;
    file.try_lock().ok()?;
    Some(file)
}

/// Au lancement de Willy : ferme les navigateurs sans fenêtre qu'un Willy arrêté brutalement a
/// laissés ouverts. Un profil dont le verrou est tenu appartient à un Willy en marche : on n'y
/// touche pas.
pub async fn close_orphans(data_dir: &Path) {
    let Ok(profiles) = std::fs::read_dir(data_dir.join("browser")) else { return };
    for profile in profiles.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        if let Some(_lock) = claim(&profile) {
            close_leftover(&profile).await;
        }
    }
}

/// Ferme un navigateur resté ouvert sur ce profil (Willy arrêté sans pouvoir le fermer).
async fn close_leftover(profile: &Path) {
    if let Some((port, path)) = read_port_file(profile)
        && let Ok(Ok(mut cdp)) = tokio::time::timeout(Duration::from_secs(2), Cdp::connect(&format!("ws://127.0.0.1:{port}{path}"))).await
    {
        let _ = tokio::time::timeout(Duration::from_secs(3), cdp.call("Browser.close", json!({}))).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    std::fs::remove_file(profile.join("DevToolsActivePort")).ok();
}

async fn launch(data_dir: &Path, session_id: &str) -> Result<Session> {
    let exe = executable().ok_or_else(|| {
        anyhow!(
            "aucun navigateur trouvé sur ce poste (Chrome, Edge, Brave ou Chromium) : installes-en un, ou donne son chemin \
             dans la variable WILLY_BROWSER"
        )
    })?;
    let profile = profile_dir(data_dir, session_id);
    std::fs::create_dir_all(&profile)?;
    let lock = claim(&profile).ok_or_else(|| anyhow!("le navigateur de cette session est déjà ouvert par un autre Willy en marche"))?;
    close_leftover(&profile).await;
    let mut child = tokio::process::Command::new(&exe)
        .args(["--headless=new", "--remote-debugging-port=0", "--no-first-run", "--no-default-browser-check"])
        .args(["--disable-extensions", "--hide-scrollbars", "--mute-audio", "--disable-background-networking"])
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--window-size={},{}", DEFAULT_SIZE.0, DEFAULT_SIZE.1))
        .arg("about:blank")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("impossible de lancer {}", exe.display()))?;
    let started = Instant::now();
    let port = loop {
        if let Some((port, _)) = read_port_file(&profile) {
            break port;
        }
        if let Some(status) = child.try_wait()? {
            bail!("le navigateur s'est arrêté au lancement ({status})");
        }
        if started.elapsed() > LAUNCH_TIMEOUT {
            bail!("le navigateur n'a pas démarré en {} s", LAUNCH_TIMEOUT.as_secs());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let pages: Value = reqwest::Client::new().get(format!("http://127.0.0.1:{port}/json/list")).send().await?.json().await?;
    let page = pages
        .as_array()
        .and_then(|list| list.iter().find(|t| t["type"] == "page"))
        .and_then(|t| t["webSocketDebuggerUrl"].as_str())
        .ok_or_else(|| anyhow!("le navigateur n'a ouvert aucune page"))?;
    let mut cdp = Cdp::connect(page).await?;
    cdp.call("Page.enable", json!({})).await?;
    let mut session = Session { cdp, _child: child, _lock: lock, size: (0, 0), url: "about:blank".into(), used: Instant::now() };
    session.resize(DEFAULT_SIZE).await?;
    Ok(session)
}

impl Browsers {
    /// La session a-t-elle une page ouverte, et à quelle adresse ?
    pub async fn current_url(&self, session_id: &str) -> Option<String> {
        let session = self.open.lock().await.get(session_id).cloned()?;
        let url = session.lock().await.url.clone();
        Some(url)
    }

    /// Le navigateur de la session, lancé s'il ne l'est pas (ou plus).
    async fn session(&self, data_dir: &Path, session_id: &str) -> Result<Arc<Mutex<Session>>> {
        let mut open = self.open.lock().await;
        if let Some(session) = open.get(session_id) {
            return Ok(session.clone());
        }
        let session = Arc::new(Mutex::new(launch(data_dir, session_id).await?));
        open.insert(session_id.to_string(), session.clone());
        self.close_when_idle(session_id.to_string(), Arc::downgrade(&session));
        Ok(session)
    }

    /// Ferme le navigateur de la session quand il n'a plus servi depuis `IDLE`.
    fn close_when_idle(&self, session_id: String, session: std::sync::Weak<Mutex<Session>>) {
        let open = self.open.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                let Some(live) = session.upgrade() else { return };
                if live.lock().await.used.elapsed() < IDLE {
                    continue;
                }
                let mut open = open.lock().await;
                if open.get(&session_id).is_some_and(|s| Arc::ptr_eq(s, &live)) {
                    open.remove(&session_id);
                }
                return;
            }
        });
    }

    /// Exécute un outil du navigateur pour la session.
    pub async fn run(&self, data_dir: &Path, root: &Path, session_id: &str, tool: &str, args: &Value) -> Result<Shot> {
        if tool != "browser_open" && !self.open.lock().await.contains_key(session_id) {
            bail!("aucune page n'est ouverte : commence par browser_open");
        }
        let session = self.session(data_dir, session_id).await?;
        let mut s = session.lock().await;
        s.used = Instant::now();
        let result = s.act(root, tool, args).await;
        s.used = Instant::now();
        let dead = s.cdp.dead;
        drop(s);
        // Un navigateur qui ne répond plus est relancé au prochain appel.
        if dead {
            self.open.lock().await.remove(session_id);
        }
        result
    }

    /// Ferme le navigateur de la session et oublie son profil (session supprimée).
    pub fn forget(&self, data_dir: &Path, session_id: &str) {
        let profile = profile_dir(data_dir, session_id);
        match self.open.try_lock() {
            Ok(mut open) => {
                open.remove(session_id);
            }
            // Un outil du navigateur tourne encore : on ferme dès qu'il rend la main.
            Err(_) => {
                if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                    let (open, id, profile) = (self.open.clone(), session_id.to_string(), profile.clone());
                    runtime.spawn(async move {
                        open.lock().await.remove(&id);
                        std::fs::remove_dir_all(profile).ok();
                    });
                }
            }
        }
        std::fs::remove_dir_all(profile).ok();
    }

    /// Ferme tous les navigateurs (fermeture de l'app).
    pub fn close_all(&self) {
        if let Ok(mut open) = self.open.try_lock() {
            open.clear();
        }
    }
}

fn size_arg(args: &Value, current: (u32, u32)) -> (u32, u32) {
    let side =
        |key: &str, range: std::ops::RangeInclusive<u32>, current: u32| crate::tools::number_in(&args[key], &range).unwrap_or(current);
    (side("width", WIDTH, current.0), side("height", HEIGHT, current.1))
}

impl Session {
    async fn act(&mut self, root: &Path, tool: &str, args: &Value) -> Result<Shot> {
        let mut full_page = false;
        match tool {
            "browser_open" => {
                let url = target_url(root, args["url"].as_str().ok_or_else(|| anyhow!("argument manquant : url"))?);
                self.resize(size_arg(args, DEFAULT_SIZE)).await?;
                let r = self.cdp.call("Page.navigate", json!({ "url": url })).await?;
                if let Some(error) = r["errorText"].as_str().filter(|e| !e.is_empty()) {
                    bail!("impossible d'ouvrir {url} : {error}");
                }
                self.url = url;
                self.settle().await;
            }
            "browser_click" => {
                let target = args["target"].as_str().ok_or_else(|| anyhow!("argument manquant : target"))?;
                let (x, y) = self.locate(target).await?;
                self.click(x, y).await?;
                self.settle().await;
            }
            "browser_type" => {
                let target = args["target"].as_str().ok_or_else(|| anyhow!("argument manquant : target"))?;
                let text = args["text"].as_str().ok_or_else(|| anyhow!("argument manquant : text"))?;
                self.fill(target, text).await?;
                if args["submit"].as_bool() == Some(true) {
                    let key = json!({ "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "text": "\r" });
                    for kind in ["keyDown", "keyUp"] {
                        let mut event = key.clone();
                        event["type"] = json!(kind);
                        self.cdp.call("Input.dispatchKeyEvent", event).await?;
                    }
                }
                self.settle().await;
            }
            "browser_look" => {
                let size = size_arg(args, self.size);
                if size != self.size {
                    self.resize(size).await?;
                    tokio::time::sleep(SETTLE).await;
                }
                if let Some(scroll) = args["scroll"].as_str() {
                    let js = match scroll {
                        "down" => "scrollBy(0, innerHeight * 0.85)",
                        "up" => "scrollBy(0, -innerHeight * 0.85)",
                        "top" => "scrollTo(0, 0)",
                        _ => "scrollTo(0, document.documentElement.scrollHeight)",
                    };
                    self.cdp.eval(js).await?;
                    tokio::time::sleep(SETTLE).await;
                }
                full_page = args["full_page"].as_bool() == Some(true);
            }
            other => bail!("outil inconnu : {other}"),
        }
        let state = self.cdp.eval(&SNAPSHOT_JS.replace("__MAX__", &MAX_ELEMENTS.to_string())).await?;
        if let Some(url) = state["url"].as_str() {
            self.url = url.to_string();
        }
        let picture = self.capture(full_page).await?;
        Ok(Shot { text: describe(&state), picture })
    }

    async fn resize(&mut self, size: (u32, u32)) -> Result<()> {
        let mobile = size.0 < MOBILE_BELOW;
        self.cdp
            .call(
                "Emulation.setDeviceMetricsOverride",
                json!({ "width": size.0, "height": size.1, "deviceScaleFactor": 1, "mobile": mobile }),
            )
            .await?;
        self.cdp.call("Emulation.setTouchEmulationEnabled", json!({ "enabled": mobile })).await?;
        self.size = size;
        Ok(())
    }

    /// Attend la fin du chargement (une action peut avoir changé de page), puis que la page se pose.
    async fn settle(&mut self) {
        tokio::time::sleep(Duration::from_millis(150)).await;
        let started = Instant::now();
        while started.elapsed() < LOAD_TIMEOUT {
            // Pendant un changement de page l'évaluation peut échouer : on réessaie.
            if self.cdp.eval("document.readyState").await.is_ok_and(|v| v == "complete") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        tokio::time::sleep(SETTLE).await;
    }

    /// Le centre de l'élément visé, amené à l'écran.
    async fn locate(&mut self, target: &str) -> Result<(f64, f64)> {
        let found = self.cdp.eval(&format!("({LOCATE_JS})({})", json!(target))).await?;
        match (found["x"].as_f64(), found["y"].as_f64()) {
            (Some(x), Some(y)) => Ok((x, y)),
            _ => bail!("élément introuvable dans la page : {target}. Reprends un numéro de la dernière liste, ou appelle browser_look."),
        }
    }

    async fn click(&mut self, x: f64, y: f64) -> Result<()> {
        self.cdp.call("Input.dispatchMouseEvent", json!({ "type": "mouseMoved", "x": x, "y": y })).await?;
        for kind in ["mousePressed", "mouseReleased"] {
            self.cdp.call("Input.dispatchMouseEvent", json!({ "type": kind, "x": x, "y": y, "button": "left", "clickCount": 1 })).await?;
        }
        Ok(())
    }

    /// Remplace le contenu d'un champ ; pour une liste, choisit l'option de ce texte.
    async fn fill(&mut self, target: &str, text: &str) -> Result<()> {
        let (x, y) = self.locate(target).await?;
        let kind = self.cdp.eval(&format!("({FOCUS_JS})({})", json!(text))).await?;
        match kind.as_str() {
            Some("select") => Ok(()),
            Some("missing-option") => bail!("la liste {target} n'a pas d'option « {text} »"),
            _ => {
                self.click(x, y).await?;
                self.cdp.eval(&format!("({FOCUS_JS})(null)")).await?;
                self.cdp.call("Input.insertText", json!({ "text": text })).await?;
                Ok(())
            }
        }
    }

    async fn capture(&mut self, full_page: bool) -> Result<Option<Picture>> {
        let mut params = json!({ "format": "png" });
        if full_page {
            let metrics = self.cdp.call("Page.getLayoutMetrics", json!({})).await?;
            let content = &metrics["cssContentSize"];
            if let (Some(width), Some(height)) = (content["width"].as_f64(), content["height"].as_f64()) {
                params["captureBeyondViewport"] = json!(true);
                params["clip"] = json!({ "x": 0, "y": 0, "width": width, "height": height.min(FULL_PAGE_MAX), "scale": 1 });
            }
        }
        let shot = self.cdp.call("Page.captureScreenshot", params).await?;
        Ok(Picture::new("image/png", shot["data"].as_str().unwrap_or("")))
    }
}
