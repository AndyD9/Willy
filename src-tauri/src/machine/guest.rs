//! `willy-guest`, l'agent dans la machine (`guest.py`), et le client qui lui parle depuis l'app.
//!
//! L'app dépose le script dans le dossier partagé à chaque démarrage ; le script de démarrage de
//! la machine installe ses paquets s'il en manque et le lance comme service sous `willy`. Il
//! écoute sur vsock, port `PORT`. Une connexion = une demande : une ligne JSON envoyée, des
//! lignes JSON reçues, la dernière avec `ok`. Fermer la connexion arrête la commande en cours.
use anyhow::{Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

pub const PORT: u32 = 7322;
/// Nom du script dans le dossier partagé de la machine.
pub const SCRIPT_NAME: &str = "willy-guest.py";
pub const SCRIPT: &str = include_str!("guest.py");
/// Paquets Debian installés au démarrage s'il en manque : ceux de willy-guest (gestes par
/// xdotool, captures par Pillow, accessibilité par AT-SPI), et les traductions de Chromium, que
/// l'agent utilise pour le web.
pub const PACKAGES: [&str; 4] = ["xdotool", "python3-pil", "python3-pyatspi", "chromium-l10n"];

/// Résultat d'une commande lancée dans la machine.
#[derive(Debug, Clone, PartialEq)]
pub struct Exec {
    /// Sortie standard et erreurs, mêlées.
    pub output: String,
    /// Code de sortie ; aucun si elle a été tuée.
    pub exit: Option<i32>,
    pub timed_out: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub size: u64,
}

pub struct Screenshot {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Mémoire et disque vus de l'intérieur de la machine, en octets.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, serde::Deserialize)]
pub struct Stats {
    pub mem_total: u64,
    pub mem_used: u64,
    pub disk_total: u64,
    pub disk_used: u64,
}

/// Arbre d'accessibilité du bureau rendu en texte : une ligne par élément, numérotée.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub text: String,
    pub elements: u32,
    /// Coupé : il y avait plus d'éléments que ce qui est rendu.
    pub truncated: bool,
}

/// Où viser : des coordonnées à l'écran, ou un élément numéroté par le dernier `look`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Target {
    Point { x: i32, y: i32 },
    Element { element: u32 },
}

/// Un geste au clavier ou à la souris.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Gesture {
    Click {
        #[serde(flatten)]
        at: Target,
        button: u8,
        count: u8,
    },
    /// `dy` crans vers le bas (négatif : vers le haut).
    Scroll {
        #[serde(flatten)]
        at: Target,
        dy: i32,
    },
    Drag {
        #[serde(flatten)]
        at: Target,
        to_x: i32,
        to_y: i32,
    },
    Type { text: String },
    /// Touches au format xdotool, séparées par des espaces : `ctrl+l Return`.
    Key { keys: String },
}

/// Envoie une demande sur `stream` et lit les réponses jusqu'à la dernière (`ok`). Chaque
/// morceau de sortie (`out`) passe par `on_out` au fil de l'eau.
async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(stream: S, req: &Value, mut on_out: impl FnMut(&str)) -> Result<Value> {
    let mut stream = BufReader::new(stream);
    let mut line = serde_json::to_vec(req)?;
    line.push(b'\n');
    stream.get_mut().write_all(&line).await?;
    let mut buf = String::new();
    loop {
        buf.clear();
        if stream.read_line(&mut buf).await? == 0 {
            bail!("willy-guest a coupé la connexion sans répondre");
        }
        let v: Value = serde_json::from_str(buf.trim_end())?;
        if let Some(out) = v["out"].as_str() {
            on_out(out);
            continue;
        }
        return match v["ok"].as_bool() {
            Some(true) => Ok(v),
            _ => Err(anyhow!("willy-guest : {}", v["error"].as_str().unwrap_or("réponse illisible"))),
        };
    }
}

fn bytes_of(v: &Value, key: &str) -> Result<Vec<u8>> {
    Ok(B64.decode(v[key].as_str().ok_or_else(|| anyhow!("réponse sans {key}"))?)?)
}

#[cfg(target_os = "macos")]
pub use client::Guest;

#[cfg(target_os = "macos")]
mod client {
    use super::*;
    use crate::machine::vz::Vm;
    use std::sync::Arc;
    use std::time::Duration;

    const ANSWER: Duration = Duration::from_secs(120);

    /// Client de `willy-guest` dans une machine allumée.
    pub struct Guest {
        vm: Arc<Vm>,
    }

    impl Guest {
        pub(crate) fn new(vm: Arc<Vm>) -> Guest {
            Guest { vm }
        }

        async fn request(&self, req: Value, on_out: impl FnMut(&str)) -> Result<Value> {
            let fd = self.vm.connect(PORT).await.map_err(|e| anyhow!("willy-guest ne répond pas : {e}"))?;
            let std = std::os::unix::net::UnixStream::from(fd);
            std.set_nonblocking(true)?;
            exchange(tokio::net::UnixStream::from_std(std)?, &req, on_out).await
        }

        /// Une demande qui doit aboutir vite, à la différence d'une commande (`exec`) : une machine
        /// figée ne retient pas qui l'attend.
        async fn ask(&self, req: Value) -> Result<Value> {
            let answer = tokio::time::timeout(ANSWER, self.request(req, |_| {})).await;
            answer.map_err(|_| anyhow!("willy-guest n'a pas répondu en {} s", ANSWER.as_secs()))?
        }

        /// Version de `willy-guest`.
        pub async fn hello(&self) -> Result<String> {
            let v = self.ask(json!({"op": "hello"})).await?;
            Ok(v["version"].as_str().unwrap_or_default().to_string())
        }

        /// Lance `command` avec bash sous `willy` (dossier : `cwd`, sinon son dossier personnel).
        /// Abandonner le futur coupe la connexion : la commande et sa descendance s'arrêtent.
        pub async fn exec(
            &self,
            command: &str,
            cwd: Option<&str>,
            timeout: Option<Duration>,
            mut on_out: impl FnMut(&str),
        ) -> Result<Exec> {
            let mut output = String::new();
            let req = json!({"op": "exec", "command": command, "cwd": cwd, "timeout": timeout.map(|t| t.as_secs_f64())});
            let v = self
                .request(req, |s| {
                    output.push_str(s);
                    on_out(s);
                })
                .await?;
            Ok(Exec {
                output,
                exit: v["exit"].as_i64().map(|c| c as i32),
                timed_out: v["timeout"].as_bool().unwrap_or(false),
            })
        }

        /// Chemins relatifs : depuis `/home/willy`.
        pub async fn read(&self, path: &str) -> Result<Vec<u8>> {
            bytes_of(&self.ask(json!({"op": "read", "path": path})).await?, "data")
        }

        /// Écrit le fichier (et ses dossiers parents) d'un coup.
        pub async fn write(&self, path: &str, data: &[u8]) -> Result<()> {
            self.ask(json!({"op": "write", "path": path, "data": B64.encode(data)})).await?;
            Ok(())
        }

        /// Dossiers d'abord, puis par nom.
        pub async fn list(&self, path: &str) -> Result<Vec<Entry>> {
            let v = self.ask(json!({"op": "list", "path": path})).await?;
            Ok(serde_json::from_value(v["entries"].clone())?)
        }

        /// Capture de l'écran en PNG, réduite à `width` pixels de large si elle est plus grande.
        pub async fn screenshot(&self, width: Option<u32>) -> Result<Screenshot> {
            let v = self.ask(json!({"op": "screenshot", "width": width})).await?;
            Ok(Screenshot {
                png: bytes_of(&v, "png")?,
                width: v["width"].as_u64().unwrap_or(0) as u32,
                height: v["height"].as_u64().unwrap_or(0) as u32,
            })
        }

        pub async fn input(&self, gesture: &Gesture) -> Result<()> {
            let mut req = serde_json::to_value(gesture)?;
            req["op"] = json!("input");
            self.request(req, |_| {}).await?;
            Ok(())
        }

        /// Mémoire et disque ; `sync` : vider d'abord les écritures en attente sur le disque.
        pub async fn stats(&self, sync: bool) -> Result<Stats> {
            Ok(serde_json::from_value(self.ask(json!({"op": "stats", "sync": sync})).await?)?)
        }

        /// Les fenêtres affichées et leurs éléments, numérotés pour `Target::Element`.
        pub async fn look(&self) -> Result<Look> {
            let v = self.ask(json!({"op": "look"})).await?;
            Ok(Look {
                text: v["text"].as_str().unwrap_or_default().to_string(),
                elements: v["elements"].as_u64().unwrap_or(0) as u32,
                truncated: v["truncated"].as_bool().unwrap_or(false),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    /// Un faux willy-guest : lit la demande, renvoie `replies`, et rend la demande reçue.
    async fn fake(replies: &'static str, req: Value, on_out: impl FnMut(&str)) -> (Result<Value>, Value) {
        let (app, mut guest) = tokio::io::duplex(1 << 16);
        let server = tokio::spawn(async move {
            let mut got = Vec::new();
            loop {
                let mut b = [0u8; 1024];
                let n = guest.read(&mut b).await.unwrap();
                got.extend_from_slice(&b[..n]);
                if n == 0 || got.contains(&b'\n') {
                    break;
                }
            }
            guest.write_all(replies.as_bytes()).await.unwrap();
            serde_json::from_slice::<Value>(got.split(|b| *b == b'\n').next().unwrap()).unwrap()
        });
        let r = exchange(app, &req, on_out).await;
        (r, server.await.unwrap())
    }

    #[tokio::test]
    async fn output_streams_then_the_last_line_answers() {
        let mut seen = Vec::new();
        let (r, req) = fake(
            "{\"out\":\"un\\n\"}\n{\"out\":\"deux\\n\"}\n{\"ok\":true,\"exit\":0,\"timeout\":false}\n",
            json!({"op": "exec", "command": "echo"}),
            |s| seen.push(s.to_string()),
        )
        .await;
        assert_eq!(req["op"], "exec");
        assert_eq!(seen, ["un\n", "deux\n"]);
        assert_eq!(r.unwrap()["exit"], 0);
    }

    #[tokio::test]
    async fn a_guest_error_or_a_cut_connection_is_an_error() {
        let (r, _) = fake("{\"ok\":false,\"error\":\"FileNotFoundError: x\"}\n", json!({"op": "read"}), |_| {}).await;
        assert!(r.unwrap_err().to_string().contains("FileNotFoundError"));
        let (r, _) = fake("{\"out\":\"début\"}\n", json!({"op": "exec"}), |_| {}).await;
        assert!(r.unwrap_err().to_string().contains("coupé"));
    }

    #[test]
    fn gestures_read_as_the_guest_expects() {
        let click = Gesture::Click { at: Target::Element { element: 3 }, button: 1, count: 2 };
        assert_eq!(serde_json::to_value(click).unwrap(), json!({"action": "click", "element": 3, "button": 1, "count": 2}));
        let scroll = Gesture::Scroll { at: Target::Point { x: 10, y: 20 }, dy: -3 };
        assert_eq!(serde_json::to_value(scroll).unwrap(), json!({"action": "scroll", "x": 10, "y": 20, "dy": -3}));
        let key = Gesture::Key { keys: "ctrl+l Return".into() };
        assert_eq!(serde_json::to_value(key).unwrap(), json!({"action": "key", "keys": "ctrl+l Return"}));
    }

    /// Le script parle le même protocole que le client : port, opérations et gestes.
    #[test]
    fn the_script_matches_the_client() {
        assert!(SCRIPT.contains(&format!("PORT = {PORT}")));
        // Le proxy : là où l'app l'écoute, et là où la machine le cherche.
        assert!(SCRIPT.contains(&format!("PROXY_PORT = {}", crate::machine::network::PORT)));
        let (host, port) = crate::machine::network::GUEST_PROXY.trim_start_matches("http://").split_once(':').unwrap();
        assert!(SCRIPT.contains(&format!("PROXY_ADDR = (\"{host}\", {port})")));
        for op in ["hello", "exec", "read", "write", "list", "screenshot", "input", "look", "stats"] {
            assert!(SCRIPT.contains(&format!("\"{op}\": op_{op}")), "opération {op}");
        }
        for action in ["click", "scroll", "drag", "type", "key"] {
            assert!(SCRIPT.contains(&format!("action == \"{action}\"")), "geste {action}");
        }
    }
}
