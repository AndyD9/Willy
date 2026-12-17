//! Le réseau de la machine : un proxy HTTP(S) dans l'app, joint par vsock. Dans la machine,
//! `willy-guest` écoute `127.0.0.1:3128` (le proxy que tout y utilise par défaut) et passe
//! chaque connexion à l'app ; l'app note le domaine demandé, puis ouvre la connexion elle-même.
//! Des requêtes `CONNECT`, on voit le domaine, pas le contenu.
//!
//! Le proxy refuse tout quand Internet est coupé (la carte réseau débranchée ne suffit pas : vsock
//! ne passe pas par elle), et refuse toujours les adresses propres au Mac (`127.0.0.1`…), que la
//! machine ne voit pas autrement. Limite connue : l'agent est administrateur de sa machine et peut
//! se passer du proxy tant que la carte est branchée.

use crate::clock::now_secs as now;
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::path::{Path, PathBuf};

/// Port vsock où l'app écoute le proxy de la machine.
pub const PORT: u32 = 7323;
/// Le proxy, vu de la machine.
pub const GUEST_PROXY: &str = "http://127.0.0.1:3128";
const LOG: &str = "reseau.jsonl";
const OLD_LOG: &str = "reseau.1.jsonl";
/// Au-delà, le journal passe en `reseau.1.jsonl` (l'ancien part) : deux fichiers au plus.
const MAX_LOG: u64 = 5 << 20;
/// Taille au plus de l'en-tête d'une requête.
const MAX_HEAD: usize = 32 << 10;

/// Une connexion demandée par la machine.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Entry {
    /// Secondes depuis 1970.
    pub t: u64,
    pub host: String,
    pub port: u16,
    /// `CONNECT` (HTTPS), ou la méthode HTTP.
    pub method: String,
    /// Dernière conversation de l'Assistant à avoir agi dans la machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Refusée, et pourquoi.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
}

/// Ce que la page Réseau affiche : par heure, domaine et conversation.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Row {
    /// Début de l'heure, en secondes depuis 1970.
    pub hour: u64,
    pub host: String,
    pub session: Option<String>,
    pub requests: u32,
    pub blocked: u32,
    /// Titre de la conversation, ajouté par la commande qui sert la page.
    pub title: Option<String>,
}

/// Une requête lue par le proxy.
#[derive(Debug, PartialEq)]
pub struct Request {
    pub method: String,
    pub host: String,
    pub port: u16,
    /// HTTP simple : l'en-tête à envoyer au serveur (chemin seul, connexion fermée après la
    /// réponse : la suivante peut viser un autre domaine). Rien pour `CONNECT`.
    pub forward: Option<Vec<u8>>,
}

fn host_port(authority: &str, default_port: u16) -> Result<(String, u16)> {
    let (host, port) = match authority.strip_prefix('[') {
        // [::1]:443
        Some(rest) => {
            let (h, after) = rest.split_once(']').ok_or_else(|| anyhow!("adresse invalide : {authority}"))?;
            (h, after.strip_prefix(':'))
        }
        None => match authority.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        },
    };
    let port = match port {
        Some(p) => p.parse().map_err(|_| anyhow!("port invalide : {authority}"))?,
        None => default_port,
    };
    let ok = !host.is_empty() && host.len() < 256 && host.chars().all(|c| c.is_ascii_alphanumeric() || ".-_:".contains(c));
    if !ok || port == 0 {
        bail!("adresse invalide : {authority}");
    }
    Ok((host.to_ascii_lowercase(), port))
}

/// Lit l'en-tête d'une requête faite au proxy (jusqu'à la ligne vide comprise).
pub fn parse_head(head: &[u8]) -> Result<Request> {
    let text = std::str::from_utf8(head).map_err(|_| anyhow!("en-tête illisible"))?;
    let mut lines = text.split("\r\n");
    let first = lines.next().unwrap_or_default();
    let mut parts = first.split(' ');
    let (Some(method), Some(target), Some(version), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        bail!("requête invalide : {first}");
    };
    if !version.starts_with("HTTP/1.") || method.is_empty() || !method.chars().all(|c| c.is_ascii_uppercase()) {
        bail!("requête invalide : {first}");
    }
    if method == "CONNECT" {
        let (host, port) = host_port(target, 443)?;
        return Ok(Request { method: method.into(), host, port, forward: None });
    }
    let rest = target.strip_prefix("http://").ok_or_else(|| anyhow!("le proxy ne prend que http:// et CONNECT : {target}"))?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = host_port(authority, 80)?;
    let mut forward = format!("{method} {path} {version}\r\n");
    for line in lines.filter(|l| !l.is_empty()) {
        let name = line.split(':').next().unwrap_or_default().trim().to_ascii_lowercase();
        if !["connection", "proxy-connection", "keep-alive", "proxy-authorization"].contains(&name.as_str()) {
            forward.push_str(line);
            forward.push_str("\r\n");
        }
    }
    forward.push_str("Connection: close\r\n\r\n");
    Ok(Request { method: method.into(), host, port, forward: Some(forward.into_bytes()) })
}

/// Une adresse que la machine peut joindre par le proxy : pas celles propres au Mac (boucle
/// locale), ni les adresses de lien local ou de diffusion.
pub fn reachable(ip: &IpAddr) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(*ip),
        _ => *ip,
    };
    match ip {
        IpAddr::V4(v4) => !(v4.is_loopback() || v4.is_unspecified() || v4.is_link_local() || v4.is_multicast() || v4.is_broadcast()),
        IpAddr::V6(v6) => !(v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() || (v6.segments()[0] & 0xffc0) == 0xfe80),
    }
}

fn log_paths(machine_dir: &Path) -> (PathBuf, PathBuf) {
    (machine_dir.join(LOG), machine_dir.join(OLD_LOG))
}

/// Ajoute une ligne au journal.
pub fn record(machine_dir: &Path, entry: &Entry) {
    use std::io::Write;
    let (log, old) = log_paths(machine_dir);
    if std::fs::metadata(&log).is_ok_and(|m| m.len() > MAX_LOG) {
        std::fs::rename(&log, &old).ok();
    }
    if let (Ok(mut f), Ok(line)) = (std::fs::OpenOptions::new().create(true).append(true).open(&log), serde_json::to_string(entry)) {
        let _ = writeln!(f, "{line}");
    }
}

/// Les connexions depuis `since` (secondes depuis 1970), regroupées par heure, domaine et
/// conversation : les heures récentes d'abord, puis les domaines les plus demandés.
pub fn summary(machine_dir: &Path, since: u64) -> Vec<Row> {
    let (log, old) = log_paths(machine_dir);
    let mut rows: std::collections::HashMap<(u64, String, Option<String>), Row> = Default::default();
    for path in [old, log] {
        let Ok(text) = std::fs::read_to_string(path) else { continue };
        for e in text.lines().filter_map(|l| serde_json::from_str::<Entry>(l).ok()).filter(|e| e.t >= since) {
            let hour = e.t - e.t % 3600;
            let row = rows.entry((hour, e.host.clone(), e.session.clone())).or_insert_with(|| Row {
                hour,
                host: e.host.clone(),
                session: e.session.clone(),
                requests: 0,
                blocked: 0,
                title: None,
            });
            row.requests += 1;
            row.blocked += u32::from(e.blocked.is_some());
        }
    }
    let mut rows: Vec<Row> = rows.into_values().collect();
    rows.sort_by(|a, b| b.hour.cmp(&a.hour).then(b.requests.cmp(&a.requests)).then(a.host.cmp(&b.host)));
    rows
}

#[cfg(target_os = "macos")]
pub use serve::serve;

#[cfg(target_os = "macos")]
mod serve {
    use super::*;
    use crate::machine::Paths;
    use crate::machine::vz::Incoming;
    use crate::state::AppState;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpStream, UnixStream};

    const HEAD_WAIT: Duration = Duration::from_secs(30);
    const CONNECT_WAIT: Duration = Duration::from_secs(15);

    /// Sert les connexions que la machine ouvre vers le proxy, jusqu'à son arrêt.
    pub async fn serve(state: Arc<AppState>, mut incoming: Incoming) {
        while let Some(fd) = incoming.recv().await {
            let state = state.clone();
            tokio::spawn(async move {
                let std = std::os::unix::net::UnixStream::from(fd);
                if std.set_nonblocking(true).is_err() {
                    return;
                }
                if let Ok(stream) = UnixStream::from_std(std) {
                    let _ = handle(&state, stream).await;
                }
            });
        }
    }

    async fn reply(stream: &mut UnixStream, status: &str, text: &str) -> Result<()> {
        let body = format!("{text}\n");
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes()).await?;
        stream.write_all(body.as_bytes()).await?;
        Ok(())
    }

    async fn read_head(stream: &mut UnixStream) -> Result<(Vec<u8>, Vec<u8>)> {
        let mut buf = Vec::with_capacity(4096);
        let mut chunk = [0u8; 4096];
        loop {
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                bail!("connexion fermée avant la requête");
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let rest = buf.split_off(i + 4);
                return Ok((buf, rest));
            }
            if buf.len() > MAX_HEAD {
                bail!("en-tête trop long");
            }
        }
    }

    async fn handle(state: &Arc<AppState>, mut stream: UnixStream) -> Result<()> {
        let (head, rest) = tokio::time::timeout(HEAD_WAIT, read_head(&mut stream)).await??;
        let req = match parse_head(&head) {
            Ok(r) => r,
            Err(e) => return reply(&mut stream, "400 Bad Request", &format!("{e:#}")).await,
        };
        let dir = Paths::new(&state.data_dir).dir;
        let mut entry = Entry {
            t: now(),
            host: req.host.clone(),
            port: req.port,
            method: req.method.clone(),
            session: state.machine.last_session(),
            blocked: None,
        };
        let refuse = |entry: &mut Entry, why: &str| {
            entry.blocked = Some(why.to_string());
            record(&dir, entry);
        };
        // Guetté avant de lire le réglage : une coupure entre les deux n'est pas manquée.
        let cut = state.machine.internet_cut.notified();
        tokio::pin!(cut);
        cut.as_mut().enable();
        if !crate::machine::Config::load(&Paths::new(&state.data_dir).config()).internet {
            refuse(&mut entry, "Internet coupé");
            return reply(&mut stream, "403 Forbidden", "Internet est coupé dans la machine de Willy.").await;
        }
        let addrs: Vec<_> = match tokio::time::timeout(CONNECT_WAIT, tokio::net::lookup_host((req.host.as_str(), req.port))).await {
            Ok(Ok(a)) => a.collect(),
            _ => {
                record(&dir, &entry);
                return reply(&mut stream, "502 Bad Gateway", &format!("domaine introuvable : {}", req.host)).await;
            }
        };
        let open: Vec<_> = addrs.iter().filter(|a| reachable(&a.ip())).copied().collect();
        if open.is_empty() {
            refuse(&mut entry, "adresse du Mac");
            return reply(&mut stream, "403 Forbidden", "Cette adresse est celle du Mac : la machine n'y a pas accès.").await;
        }
        record(&dir, &entry);
        let mut upstream = None;
        for addr in open {
            if let Ok(Ok(s)) = tokio::time::timeout(CONNECT_WAIT, TcpStream::connect(addr)).await {
                upstream = Some(s);
                break;
            }
        }
        let Some(mut upstream) = upstream else {
            return reply(&mut stream, "502 Bad Gateway", &format!("{} ne répond pas", req.host)).await;
        };
        match &req.forward {
            None => stream.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").await?,
            Some(head) => upstream.write_all(head).await?,
        }
        upstream.write_all(&rest).await?;
        tokio::select! {
            copied = tokio::io::copy_bidirectional(&mut stream, &mut upstream) => copied.map(drop).map_err(Into::into),
            _ = cut => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connect_and_plain_http_requests_are_read() {
        let r = parse_head(b"CONNECT www.Debian.org:443 HTTP/1.1\r\nHost: www.debian.org:443\r\n\r\n").unwrap();
        assert_eq!((r.method.as_str(), r.host.as_str(), r.port, r.forward), ("CONNECT", "www.debian.org", 443, None));
        let r = parse_head(b"CONNECT [2001:db8::1]:8443 HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!((r.host.as_str(), r.port), ("2001:db8::1", 8443));

        let r = parse_head(
            b"GET http://deb.debian.org/debian/dists/trixie/InRelease HTTP/1.1\r\nHost: deb.debian.org\r\nProxy-Connection: keep-alive\r\nConnection: keep-alive\r\nUser-Agent: apt\r\n\r\n",
        )
        .unwrap();
        assert_eq!((r.host.as_str(), r.port), ("deb.debian.org", 80));
        let forward = String::from_utf8(r.forward.unwrap()).unwrap();
        assert_eq!(
            forward,
            "GET /debian/dists/trixie/InRelease HTTP/1.1\r\nHost: deb.debian.org\r\nUser-Agent: apt\r\nConnection: close\r\n\r\n"
        );
        let r = parse_head(b"GET http://exemple.fr:8080 HTTP/1.0\r\n\r\n").unwrap();
        assert_eq!((r.port, r.forward.unwrap().starts_with(b"GET / HTTP/1.0\r\n")), (8080, true));
    }

    #[test]
    fn odd_requests_are_refused() {
        for head in [
            &b"GET /chemin HTTP/1.1\r\n\r\n"[..],
            b"GET https://exemple.fr/ HTTP/1.1\r\n\r\n",
            b"CONNECT exemple.fr:0 HTTP/1.1\r\n\r\n",
            b"CONNECT ex ample.fr:443 HTTP/1.1\r\n\r\n",
            b"CONNECT exemple.fr:443\r\n\r\n",
            b"connect exemple.fr:443 HTTP/1.1\r\n\r\n",
            b"\xff\xfe\r\n\r\n",
        ] {
            assert!(parse_head(head).is_err(), "{}", String::from_utf8_lossy(head));
        }
    }

    #[test]
    fn the_mac_itself_is_out_of_reach() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        for blocked in ["127.0.0.1", "127.8.8.8", "0.0.0.0", "169.254.169.254", "::1", "::ffff:127.0.0.1", "fe80::1", "224.0.0.1"] {
            assert!(!reachable(&ip(blocked)), "{blocked}");
        }
        for open in ["93.184.215.14", "192.168.1.20", "2a00:1450:4007::64", "10.0.0.1"] {
            assert!(reachable(&ip(open)), "{open}");
        }
    }

    #[test]
    fn the_journal_is_summed_by_hour_domain_and_conversation() {
        let dir = crate::testing::temp_dir();
        let e = |t: u64, host: &str, session: Option<&str>, blocked: bool| Entry {
            t,
            host: host.into(),
            port: 443,
            method: "CONNECT".into(),
            session: session.map(Into::into),
            blocked: blocked.then(|| "Internet coupé".into()),
        };
        let h = 500_000 * 3600; // début d'une heure
        for entry in [
            e(h + 10, "a.fr", Some("s1"), false),
            e(h + 20, "a.fr", Some("s1"), true),
            e(h + 30, "b.fr", None, false),
            e(h + 3600, "a.fr", Some("s1"), false),
            e(h - 7200, "vieux.fr", None, false),
        ] {
            record(&dir, &entry);
        }
        let rows = summary(&dir, h);
        let short: Vec<_> = rows.iter().map(|r| (r.hour - h, r.host.as_str(), r.session.as_deref(), r.requests, r.blocked)).collect();
        assert_eq!(short, [(3600, "a.fr", Some("s1"), 1, 0), (0, "a.fr", Some("s1"), 2, 1), (0, "b.fr", None, 1, 0)]);
        // Le journal trop long passe dans l'ancien, qui compte encore.
        std::fs::write(dir.join(LOG), vec![b'\n'; MAX_LOG as usize + 1]).unwrap();
        record(&dir, &e(h + 40, "c.fr", None, false));
        assert!(dir.join(OLD_LOG).exists());
        assert_eq!(summary(&dir, h).iter().filter(|r| r.host == "c.fr").count(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }
}
