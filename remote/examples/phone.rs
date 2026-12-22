//! Un faux téléphone, en attendant l'app : le vrai code du téléphone, dans un terminal.
//!
//! ```text
//! cargo run -p willy-remote --example phone -- <dossier> [lien]
//! ```
//!
//! `lien` : « Copier le lien » sous le QR code de Willy, la première fois. Le dossier garde la clé de
//! ce téléphone et celle du Mac pour les suivantes. Puis une commande par ligne :
//! `projets`, `sessions <projet>`, `nouvelle <projet>`, `ouvrir <session>`, `dire <texte>`, `oui`,
//! `non`, `stop`, `veille` (coupe et se relie, comme au retour de l'app), `objectifs`, `fin`.

use anyhow::{Context as _, Result};
use serde_json::Value;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::io::{AsyncBufReadExt as _, BufReader};
use willy_remote::iroh::{Endpoint, EndpointId, SecretKey};
use willy_remote::pairing::{Invitation, check_number};
use willy_remote::phone::{Link, Shown, Watch};
use willy_remote::protocol::{Command, Position, Update};
use willy_remote::{Reach, bind, key_text};

/// Ce que l'écran saurait.
#[derive(Default)]
struct Screen {
    at: Option<Position>,
    open: Option<String>,
    ask: Option<String>,
}

type Shared = Arc<Mutex<Screen>>;

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let dir = args.next().context("donne un dossier où garder la clé")?;
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir)?;
    let (key_file, mac_file) = (dir.join("cle"), dir.join("mac"));
    let key = match std::fs::read_to_string(&key_file) {
        Ok(text) => text.parse()?,
        Err(_) => {
            let key = SecretKey::generate();
            std::fs::write(&key_file, key_text(&key))?;
            key
        }
    };
    let endpoint = bind(key, Reach::Internet).await?;
    let (mac, code) = match args.next() {
        Some(link) => {
            let Invitation { mac, code } = link.parse()?;
            println!("Confirme sur le Mac, s'il affiche {}", check_number(&mac, &endpoint.id()));
            (mac, Some(code))
        }
        None => (std::fs::read_to_string(&mac_file).context("pas encore relié : donne le lien")?.parse()?, None),
    };
    let screen = Shared::default();
    let (mut link, mut shown) = connect(&endpoint, mac, code, &screen).await?;
    std::fs::write(&mac_file, mac.to_string())?;

    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = lines.next_line().await? {
        let (word, rest) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
        let rest = rest.to_string();
        let (open, ask) = {
            let s = screen.lock().unwrap();
            (s.open.clone().unwrap_or_default(), s.ask.clone().unwrap_or_default())
        };
        let command = match word {
            "projets" => Command::ListProjects,
            "sessions" => Command::ListSessions { project_id: rest },
            "nouvelle" => Command::CreateSession { project_id: rest, isolated: false },
            "objectifs" => Command::ObjectivesList,
            "dire" => Command::SendMessage { session_id: open, text: rest, sent_id: key_text(&SecretKey::generate()) },
            "stop" => Command::CancelTurn { session_id: open },
            "oui" | "non" => Command::RespondPermission { request_id: ask, allow: word == "oui" },
            "ouvrir" => {
                screen.lock().unwrap().open = Some(rest.clone());
                shown.show(Some(rest)).await?;
                continue;
            }
            "veille" => {
                link.close();
                (link, shown) = connect(&endpoint, mac, None, &screen).await?;
                continue;
            }
            "fin" => break,
            _ => {
                println!("? {word}");
                continue;
            }
        };
        let start = Instant::now();
        match link.run(command).await {
            Ok(answer) => println!("[{} ms] {}", start.elapsed().as_millis(), brief(&answer)),
            Err(e) => println!("échec : {e}"),
        }
    }
    link.close();
    endpoint.close().await;
    Ok(())
}

async fn connect(endpoint: &Endpoint, mac: EndpointId, code: Option<String>, screen: &Shared) -> Result<(Link, Shown)> {
    let start = Instant::now();
    let link = Link::open(endpoint, mac, "Faux téléphone", code).await?;
    println!("Relié à « {} », Willy {}, en {} ms", link.mac.name, link.mac.willy, start.elapsed().as_millis());
    let (from, open) = {
        let s = screen.lock().unwrap();
        (s.at.clone(), s.open.clone())
    };
    let (watch, shown) = link.watch(from, open).await?;
    tokio::spawn(follow(watch, screen.clone()));
    Ok((link, shown))
}

async fn follow(mut watch: Watch, screen: Shared) {
    loop {
        match watch.next().await {
            Ok(update) => show(update, &screen),
            Err(e) => return println!("(suivi terminé : {e})"),
        }
    }
}

fn show(update: Update, screen: &Shared) {
    let mut s = screen.lock().unwrap();
    match update {
        Update::Here { at, continued, running, asks } => {
            println!(
                "({} ; au travail : {} ; attendent un accord : {})",
                if continued { "la suite" } else { "à relire" },
                running.len(),
                asks.len()
            );
            s.at = Some(at);
            asks.iter().for_each(|a| event(a, &mut s));
        }
        Update::Session { id, data } => {
            println!("(session {id} : {} messages, {} octets)", data["messages"].as_array().map_or(0, Vec::len), data.to_string().len())
        }
        Update::Unreadable { id, message } => println!("(session {id} illisible : {message})"),
        Update::Events { seq, events } => {
            if let Some(at) = &mut s.at {
                at.seq = seq;
            }
            events.iter().for_each(|e| event(e, &mut s));
        }
    }
}

fn event(env: &Value, screen: &mut Screen) {
    let e = &env["event"];
    match e["type"].as_str() {
        Some("text_delta") => println!("« {} »", e["text"].as_str().unwrap_or_default()),
        Some("reasoning_delta") => println!("(réfléchit : {} caractères)", e["text"].as_str().unwrap_or_default().chars().count()),
        Some("permission_request") => {
            screen.ask = e["request_id"].as_str().map(Into::into);
            println!("ACCORD ? {} : {}", e["title"].as_str().unwrap_or_default(), e["detail"].as_str().unwrap_or_default());
        }
        Some(kind) => println!("· {kind}"),
        None => println!("· à relire : {}", env["name"].as_str().unwrap_or_default()),
    }
}

/// Une réponse sur quelques lignes : les listes par leur id et leur nom.
fn brief(answer: &Value) -> String {
    let one = |v: &Value| match (v["id"].as_str(), v["name"].as_str().or(v["title"].as_str())) {
        (Some(id), Some(name)) => format!("{id}  {name}"),
        _ => v.to_string().chars().take(200).collect(),
    };
    match answer.as_array() {
        Some(list) => list.iter().map(one).collect::<Vec<_>>().join("\n"),
        None => one(answer),
    }
}
