//! Essai jetable de la liaison entre le téléphone et le Mac (docs/PLAN-mobile.md, étape 0).
//!
//! `liaison mac` tient le rôle du Mac distant, `liaison telephone <clé>` celui du téléphone. Rien
//! de Willy ne passe : un compteur, des pings et des zéros pour le débit. Aucune adresse IP n'est
//! affichée, pour pouvoir coller les résultats tels quels.

use anyhow::{Context as _, Result, bail};
use futures_util::StreamExt;
use iroh::endpoint::{Connection, PathEvent, RecvStream, SendStream, presets};
use iroh::{Endpoint, EndpointId, SecretKey, TransportAddr};
use std::io::Write as _;
use std::time::{Duration, Instant};
use tokio::time::{sleep, timeout};

const ALPN: &[u8] = b"willy/essai-liaison/0";
/// Fichier de la clé du Mac, dans le dossier courant : la même clé d'un lancement à l'autre.
const KEY_FILE: &str = "mac.cle";
const PING: u8 = b'P';
const COUNTER: u8 = b'C';
const BULK: u8 = b'D';
const TICK: Duration = Duration::from_millis(100);
/// Au-delà, un trou dans le compteur est une coupure visible à l'écran.
const GAP: Duration = Duration::from_secs(1);
/// Sans nouvelles depuis ce temps, le téléphone refait une liaison au lieu d'attendre.
const SILENCE: Duration = Duration::from_secs(8);
const BULK_MB: usize = 5;

const USAGE: &str = "\
liaison mac
    Attend les téléphones et affiche la clé à leur donner.

liaison telephone <clé> [--relais] [--essais N] [--sans-debit]
    Mesure N liaisons à froid (5 par défaut). --relais interdit la liaison directe.

liaison telephone <clé> --suivre [--relais] [--secondes N]
    Garde la liaison ouverte et signale chaque coupure et chaque changement de chemin.";

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(|v| v.parse::<u64>());
    match args.first().map(String::as_str) {
        Some("mac") => mac().await,
        Some("telephone") => {
            let id: EndpointId = args.get(1).context(USAGE)?.parse().context("clé du Mac illisible")?;
            if flag("--suivre") {
                follow(id, flag("--relais"), value("--secondes").transpose()?).await
            } else {
                measure(id, flag("--relais"), value("--essais").transpose()?.unwrap_or(5), !flag("--sans-debit")).await
            }
        }
        _ => bail!("{USAGE}"),
    }
}

// --- Le Mac ---

fn mac_key() -> Result<SecretKey> {
    if let Ok(bytes) = std::fs::read(KEY_FILE) {
        let bytes: [u8; 32] = bytes.try_into().ok().with_context(|| format!("{KEY_FILE} abîmé"))?;
        return Ok(SecretKey::from_bytes(&bytes));
    }
    let key = SecretKey::generate();
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(KEY_FILE)?.write_all(&key.to_bytes())?;
    Ok(key)
}

async fn mac() -> Result<()> {
    let endpoint = Endpoint::builder(presets::N0).secret_key(mac_key()?).alpns(vec![ALPN.to_vec()]).bind().await?;
    timeout(Duration::from_secs(15), endpoint.online()).await.context("aucun relais joignable : Internet ?")?;
    println!("Prêt. Sur l'autre machine :\n\n  liaison telephone {}\n\nCtrl-C pour arrêter.", endpoint.id());
    while let Some(incoming) = endpoint.accept().await {
        tokio::spawn(async move {
            let Ok(conn) = incoming.await else { return };
            let who = conn.remote_id().to_string()[..8].to_string();
            println!("{who} : relié");
            while let Ok((send, recv)) = conn.accept_bi().await {
                tokio::spawn(async move {
                    let _ = answer(send, recv).await;
                });
            }
            println!("{who} : parti");
        });
    }
    Ok(())
}

async fn answer(mut send: SendStream, mut recv: RecvStream) -> Result<()> {
    let mut kind = [0u8; 1];
    recv.read_exact(&mut kind).await?;
    match kind[0] {
        PING => {
            let mut b = [0u8; 8];
            while recv.read_exact(&mut b).await.is_ok() {
                send.write_all(&b).await?;
            }
        }
        COUNTER => {
            for n in 0u64.. {
                send.write_all(&n.to_be_bytes()).await?;
                sleep(TICK).await;
            }
        }
        BULK => {
            let chunk = vec![0u8; 64 * 1024];
            for _ in 0..BULK_MB * 16 {
                send.write_all(&chunk).await?;
            }
        }
        _ => {}
    }
    send.finish()?;
    Ok(())
}

// --- Le téléphone ---

async fn phone(relay_only: bool) -> Result<Endpoint> {
    let builder = Endpoint::builder(presets::N0);
    Ok(if relay_only { builder.clear_ip_transports() } else { builder }.bind().await?)
}

fn kind_of(addr: &TransportAddr) -> &'static str {
    match addr {
        TransportAddr::Relay(_) => "relais",
        TransportAddr::Ip(a) if a.ip().is_loopback() => "directe (cette machine)",
        TransportAddr::Ip(std::net::SocketAddr::V4(a)) if a.ip().is_private() => "directe (réseau local)",
        TransportAddr::Ip(std::net::SocketAddr::V4(_)) => "directe (Internet, IPv4)",
        TransportAddr::Ip(_) => "directe (IPv6)",
        _ => "autre",
    }
}

fn current_path(conn: &Connection) -> &'static str {
    conn.paths().iter().find(|p| p.is_selected()).map_or("aucun", |p| kind_of(p.remote_addr()))
}

fn ms(d: Duration) -> String {
    format!("{} ms", d.as_millis())
}

struct Sample {
    first_answer: Duration,
    direct: Option<Duration>,
    ping: Duration,
    path: &'static str,
    mbits: Option<f64>,
}

/// Une liaison à froid, comme une app qu'on vient d'ouvrir : rien n'est gardé de la précédente.
async fn sample(id: EndpointId, relay_only: bool, bulk: bool) -> Result<Sample> {
    let start = Instant::now();
    let endpoint = phone(relay_only).await?;
    let conn = endpoint.connect(id, ALPN).await?;
    let (mut send, mut recv) = conn.open_bi().await?;
    let mut b = [0u8; 8];
    send.write_all(&[PING, 0, 0, 0, 0, 0, 0, 0, 0]).await?;
    recv.read_exact(&mut b).await?;
    let first_answer = start.elapsed();

    // La liaison commence souvent par le relais, puis passe en direct : on lui laisse dix secondes.
    let mut direct = None;
    if !relay_only {
        let mut paths = conn.paths_stream();
        if let Ok(Some(_)) = timeout(Duration::from_secs(10), paths.wait_any(|p| p.is_ip() && p.is_selected())).await {
            direct = Some(start.elapsed());
        }
    }

    let mut pings = Vec::new();
    for _ in 0..10 {
        let t = Instant::now();
        send.write_all(&b).await?;
        recv.read_exact(&mut b).await?;
        pings.push(t.elapsed());
        sleep(Duration::from_millis(50)).await;
    }
    pings.sort();

    let mut mbits = None;
    if bulk {
        let (mut send, mut recv) = conn.open_bi().await?;
        send.write_all(&[BULK]).await?;
        let t = Instant::now();
        let got = recv.read_to_end(BULK_MB * 1024 * 1024).await?.len();
        mbits = Some(got as f64 * 8.0 / 1e6 / t.elapsed().as_secs_f64());
    }
    let path = current_path(&conn);
    conn.close(0u32.into(), b"fini");
    endpoint.close().await;
    Ok(Sample { first_answer, direct, ping: pings[pings.len() / 2], path, mbits })
}

async fn measure(id: EndpointId, relay_only: bool, tries: u64, bulk: bool) -> Result<()> {
    println!("| Essai | 1re réponse | Passage en direct | Aller-retour | Débit | Chemin |");
    println!("|---|---|---|---|---|---|");
    let mut firsts = Vec::new();
    let mut directs = 0;
    for n in 1..=tries {
        match timeout(Duration::from_secs(90), sample(id, relay_only, bulk)).await.unwrap_or_else(|_| bail!("trop long")) {
            Ok(s) => {
                println!(
                    "| {n} | {} | {} | {} | {} | {} |",
                    ms(s.first_answer),
                    s.direct.map_or("non".into(), ms),
                    ms(s.ping),
                    s.mbits.map_or("—".into(), |m| format!("{m:.1} Mbit/s")),
                    s.path
                );
                firsts.push(s.first_answer);
                directs += s.direct.is_some() as u32;
            }
            Err(e) => println!("| {n} | échec : {e:#} | | | | |"),
        }
    }
    firsts.sort();
    if let (Some(mid), Some(max)) = (firsts.get(firsts.len() / 2), firsts.last()) {
        println!(
            "\n1re réponse : {} en médiane, {} au pire. Directes : {directs} sur {tries}. Réussies : {} sur {tries}.",
            ms(*mid),
            ms(*max),
            firsts.len()
        );
    }
    Ok(())
}

/// Garde une liaison ouverte : changer de réseau pendant ce temps, ou mettre la machine en veille.
async fn follow(id: EndpointId, relay_only: bool, seconds: Option<u64>) -> Result<()> {
    let endpoint = phone(relay_only).await?;
    let start = Instant::now();
    let limit = seconds.map_or(Duration::MAX, Duration::from_secs);
    let at = || format!("{:>6.1} s", start.elapsed().as_secs_f64());
    let mut last_seen: Option<Instant> = None;
    let (mut links, mut gaps, mut worst) = (0u32, 0u32, Duration::ZERO);
    println!("Change de réseau quand tu veux. Ctrl-C pour arrêter.");
    'link: while start.elapsed() < limit {
        let attempt = async {
            let conn = endpoint.connect(id, ALPN).await?;
            let (mut send, recv) = conn.open_bi().await?;
            send.write_all(&[COUNTER]).await?;
            anyhow::Ok((conn, send, recv))
        };
        let (conn, _send, mut recv) = match timeout(SILENCE, attempt).await {
            Ok(Ok(link)) => link,
            _ => {
                println!("{} | pas de liaison, nouvel essai", at());
                sleep(Duration::from_millis(500)).await;
                continue;
            }
        };
        links += 1;
        println!("{} | relié, chemin : {}", at(), current_path(&conn));
        let mut events = conn.path_events();
        let mut b = [0u8; 8];
        let mut filled = 0;
        while start.elapsed() < limit {
            tokio::select! {
                read = timeout(SILENCE, recv.read(&mut b[filled..])) => match read {
                    Ok(Ok(Some(n))) => {
                        filled = (filled + n) % b.len();
                        if let Some(gap) = last_seen.replace(Instant::now()).map(|t| t.elapsed()).filter(|g| *g > GAP) {
                            gaps += 1;
                            worst = worst.max(gap);
                            println!("{} | coupure de {:.1} s", at(), gap.as_secs_f64());
                        }
                    }
                    Ok(_) => {
                        println!("{} | liaison perdue", at());
                        continue 'link;
                    }
                    Err(_) => {
                        println!("{} | plus de nouvelles, nouvelle liaison", at());
                        conn.close(0u32.into(), b"silence");
                        continue 'link;
                    }
                },
                Some(event) = events.next() => if let PathEvent::Selected { remote_addr, .. } = event {
                    println!("{} | chemin : {}", at(), kind_of(&remote_addr));
                },
            }
        }
        conn.close(0u32.into(), b"fini");
    }
    println!("\nLiaisons : {links}. Coupures de plus d'une seconde : {gaps}, la pire de {:.1} s.", worst.as_secs_f64());
    endpoint.close().await;
    Ok(())
}
