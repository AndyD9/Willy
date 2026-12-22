//! Une liaison avec un téléphone, de sa présentation à sa fin.

use super::{Asking, Link, changed, commands, watch};
use crate::state::AppState;
use anyhow::{Result, anyhow};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Semaphore, oneshot};
use tokio::time::timeout;
use willy_remote::iroh::Endpoint;
use willy_remote::iroh::endpoint::{Connection, Incoming, RecvStream, SendStream};
use willy_remote::protocol::*;
use willy_remote::wire::{self, Limit, WireError};

/// Temps laissé à un téléphone pour se présenter.
const GREETING: Duration = Duration::from_secs(10);
/// Présentations en même temps : au-delà, les suivantes attendent leur tour.
const GREETINGS: usize = 16;
/// Demandes d'un téléphone traitées en même temps.
const STREAMS: u32 = 32;
/// Longueur au plus du nom d'un téléphone.
const NAME_MAX: usize = 40;

/// Ferme une liaison en disant pourquoi.
pub(super) fn cut(conn: &Connection, why: Refusal) {
    conn.close(why.code().into(), b"");
}

/// Accepte les liaisons tant que le point de liaison est ouvert. Le type est écrit : `apply` lance
/// cette tâche, qui peut elle-même finir par `apply`.
pub(super) fn accept(state: Arc<AppState>, endpoint: Endpoint) -> Pin<Box<dyn Future<Output = ()> + Send>> {
    Box::pin(async move {
        let greetings = Arc::new(Semaphore::new(GREETINGS));
        while let Some(incoming) = endpoint.accept().await {
            let Ok(turn) = greetings.clone().acquire_owned().await else { return };
            let state = state.clone();
            tokio::spawn(async move {
                let Ok(Some((conn, mut send, hello))) = timeout(GREETING, greeted(&state, incoming)).await else { return };
                // Présenté : attendre l'utilisateur ne retient plus les autres.
                drop(turn);
                match enter(&state, &conn, &mut send, hello).await {
                    Ok(linked) => serve(linked).await,
                    Err(why) => cut(&conn, why),
                }
            });
        }
    })
}

/// Le téléphone est-il connu ? En cas de doute (base illisible), non.
fn known(state: &AppState, key: &str) -> bool {
    super::phones(state).is_ok_and(|l| l.iter().any(|p| p.key == key))
}

/// La liaison est chiffrée et la clé d'en face prouvée. Une clé inconnue n'est écoutée que si un QR
/// code est affiché.
async fn greeted(state: &AppState, incoming: Incoming) -> Option<(Connection, SendStream, Hello)> {
    let conn = incoming.await.ok()?;
    conn.set_max_concurrent_uni_streams(0u32.into());
    conn.set_max_concurrent_bi_streams(STREAMS.into());
    if !known(state, &conn.remote_id().to_string()) && state.remote.inner.lock().unwrap().invited.is_none() {
        cut(&conn, Refusal::Unknown);
        return None;
    }
    let (send, mut recv) = conn.accept_bi().await.ok()?;
    match wire::receive(&mut recv, Limit::HELLO).await {
        Ok(Some(hello)) => Some((conn, send, hello)),
        _ => {
            cut(&conn, Refusal::Malformed);
            None
        }
    }
}

/// Accepte le téléphone, ou dit pourquoi non.
async fn enter(state: &Arc<AppState>, conn: &Connection, send: &mut SendStream, hello: Hello) -> Result<Linked, Refusal> {
    if hello.protocol < OLDEST {
        return Err(Refusal::PhoneTooOld);
    }
    let key = conn.remote_id().to_string();
    let knows = known(state, &key);
    // Un téléphone déjà ajouté qui relit un QR code le consomme aussi : l'utilisateur a fini.
    let invited = hello.code.as_deref().is_some_and(|code| spend(state, code));
    if !knows {
        if !invited {
            return Err(if hello.code.is_some() { Refusal::BadCode } else { Refusal::Unknown });
        }
        let name = shown_name(&hello.name);
        let accepted = confirmed(state, conn, &key, &name).await;
        let added = accepted && super::add(state, &key, &name).is_ok();
        changed(state);
        if !added {
            // Plus personne n'attend : la liaison s'éteint si aucun autre téléphone n'est ajouté.
            let state = state.clone();
            tokio::spawn(async move { super::apply(&state).await });
            return Err(Refusal::Declined);
        }
    }
    let linked = Linked::new(state, conn, key).ok_or(Refusal::Removed)?;
    let welcome = Welcome { protocol: PROTOCOL, name: mac_name(), willy: env!("CARGO_PKG_VERSION").into() };
    wire::send(send, &welcome).await.map_err(|_| Refusal::Malformed)?;
    let _ = send.finish();
    Ok(linked)
}

/// Utilise le code du QR code affiché : il ne sert qu'une fois.
fn spend(state: &AppState, code: &str) -> bool {
    let spent = state.remote.inner.lock().unwrap().invited.take_if(|i| crate::secrets::same(&i.code, code)).is_some();
    if spent {
        changed(state);
    }
    spent
}

/// Demande à l'utilisateur, sur le Mac, s'il reconnaît ce téléphone. Sans réponse : non.
async fn confirmed(state: &AppState, conn: &Connection, key: &str, name: &str) -> bool {
    let (answer, reply) = oneshot::channel();
    // Un autre téléphone qui attendait encore est refusé : sa question n'est plus à l'écran.
    state.remote.inner.lock().unwrap().asking = Some(Asking { key: key.into(), name: name.into(), answer });
    changed(state);
    let accepted = tokio::select! {
        said = timeout(super::INVITATION, reply) => matches!(said, Ok(Ok(true))),
        _ = conn.closed() => false,
    };
    state.remote.inner.lock().unwrap().asking.take_if(|a| a.key == key);
    accepted
}

/// Le nom que le téléphone se donne, sur une ligne et sans caractère invisible.
fn shown_name(raw: &str) -> String {
    let plain: String =
        raw.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !c.is_control() && !invisible(*c)).collect();
    let name: String = plain.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(NAME_MAX).collect();
    if name.is_empty() { "Téléphone".into() } else { name }
}

/// Espaces de largeur nulle et changements de sens d'écriture, qui feraient lire un autre nom.
fn invisible(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

/// Nom de ce Mac dans les réglages du système.
fn mac_name() -> String {
    let asked = std::process::Command::new("scutil").args(["--get", "ComputerName"]).output();
    let name = asked.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    name.filter(|n| !n.is_empty()).unwrap_or_else(|| crate::app_id::NAME.into())
}

/// Une liaison acceptée, retirée de la liste quand elle est lâchée.
struct Linked {
    state: Arc<AppState>,
    conn: Connection,
    key: String,
    id: u64,
}

impl Linked {
    /// Rien si le téléphone a été retiré entre-temps. Un téléphone n'a qu'une liaison : il en ouvre
    /// une neuve quand l'ancienne est morte, sans que le Mac le sache encore.
    fn new(state: &Arc<AppState>, conn: &Connection, key: String) -> Option<Linked> {
        let id = {
            let mut inner = state.remote.inner.lock().unwrap();
            let mut list = super::phones(state).ok()?;
            if !list.iter().any(|p| p.key == key) {
                return None;
            }
            super::seen(state, &mut list, &key);
            inner.links.iter().filter(|l| l.key == key).for_each(|l| cut(&l.conn, Refusal::Replaced));
            inner.links.retain(|l| l.key != key);
            let id = inner.next();
            inner.links.push(Link { id, key: key.clone(), conn: conn.clone() });
            id
        };
        changed(state);
        Some(Linked { state: state.clone(), conn: conn.clone(), key, id })
    }
}

impl Drop for Linked {
    fn drop(&mut self) {
        {
            let mut inner = self.state.remote.inner.lock().unwrap();
            inner.links.retain(|l| l.id != self.id);
            if let Ok(mut list) = super::phones(&self.state) {
                super::seen(&self.state, &mut list, &self.key);
            }
        }
        changed(&self.state);
    }
}

/// Répond aux demandes du téléphone jusqu'à la fin de la liaison.
async fn serve(linked: Linked) {
    while let Ok((send, recv)) = linked.conn.accept_bi().await {
        let (state, conn) = (linked.state.clone(), linked.conn.clone());
        tokio::spawn(async move {
            let _ = respond(&state, &conn, send, recv).await;
        });
    }
}

async fn respond(state: &Arc<AppState>, conn: &Connection, mut send: SendStream, mut recv: RecvStream) -> Result<()> {
    let request = match wire::receive::<Request>(&mut recv, Limit::PHONE).await {
        Ok(Some(request)) => request,
        // Une commande hors liste n'a pas de nom ici : elle arrive comme un message incompréhensible.
        Err(WireError::Malformed(_)) => return refuse(send, "Cette demande n'existe pas à distance.").await,
        Err(WireError::TooLong) => return refuse(send, "Message trop long.").await,
        _ => return Ok(()),
    };
    // Retiré pendant que sa demande arrivait : elle ne part pas.
    if conn.close_reason().is_some() {
        return Ok(());
    }
    match request {
        Request::Run { command } => {
            let answer = commands::run(state, command).await.map_or_else(|e| Answer::Error(format!("{e:#}")), Answer::Ok);
            wire::send_packed(&mut send, &answer).await?;
        }
        Request::Image { session_id, name } => match crate::images::read(&state.data_dir, &session_id, &name) {
            Ok(bytes) => {
                wire::send(&mut send, &Answer::Ok(serde_json::Value::Null)).await?;
                send.write_all(&bytes).await?;
            }
            Err(e) => return refuse(send, &format!("{e:#}")).await,
        },
        Request::Watch { from, show } => watch::run(state, from, show, &mut send, recv).await?,
    }
    send.finish().map_err(|e| anyhow!("{e}"))
}

async fn refuse(mut send: SendStream, why: &str) -> Result<()> {
    wire::send(&mut send, &Answer::Error(why.into())).await?;
    send.finish().map_err(|e| anyhow!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_name_cannot_disguise_itself() {
        assert_eq!(shown_name("  iPhone de\n Léa "), "iPhone de Léa");
        assert_eq!(shown_name("iPhone\u{202e}xuaf\u{200b}"), "iPhonexuaf");
        assert_eq!(shown_name(" \u{7}\n"), "Téléphone");
        assert_eq!(shown_name(&"é".repeat(200)).chars().count(), NAME_MAX);
    }
}
