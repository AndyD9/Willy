//! Le côté du téléphone : se relier à un Mac, lui demander quelque chose, suivre ce qui s'y passe.

use crate::ALPN;
use crate::protocol::*;
use crate::wire::{self, Limit, WireError};
use iroh::endpoint::{Connection, ConnectionError, RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr};
use serde_json::Value;

/// Taille au plus d'une image du fil.
const IMAGE_MAX: usize = 32 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum LinkError {
    /// Le Mac a coupé, et a dit pourquoi.
    #[error("{0:?}")]
    Refused(Refusal),
    /// Le Mac a répondu que la demande a échoué.
    #[error("{0}")]
    Failed(String),
    /// Mac injoignable, ou liaison perdue : en ouvrir une autre.
    #[error("{0}")]
    Lost(String),
}

/// Une liaison ouverte. Après une mise en veille du téléphone elle est morte : en ouvrir une neuve
/// aussitôt, sans attendre de s'en apercevoir.
pub struct Link {
    conn: Connection,
    pub mac: Welcome,
}

impl Link {
    /// Se relie au Mac. Avec le code d'une invitation, attend que l'utilisateur confirme sur le Mac.
    pub async fn open(endpoint: &Endpoint, mac: impl Into<EndpointAddr>, name: &str, code: Option<String>) -> Result<Link, LinkError> {
        let conn = endpoint.connect(mac, ALPN).await.map_err(|e| LinkError::Lost(format!("Mac injoignable : {e}")))?;
        let hello = Hello { protocol: PROTOCOL, name: name.into(), code };
        let mac = greet(&conn, &hello).await.map_err(|e| why(&conn, e))?;
        if mac.protocol < OLDEST {
            conn.close(Refusal::MacTooOld.code().into(), b"");
            return Err(LinkError::Refused(Refusal::MacTooOld));
        }
        Ok(Link { conn, mac })
    }

    pub async fn run(&self, command: Command) -> Result<Value, LinkError> {
        let (_, _, value) = self.ask(&Request::Run { command }).await?;
        Ok(value)
    }

    pub async fn image(&self, session_id: &str, name: &str) -> Result<Vec<u8>, LinkError> {
        let (_, mut recv, _) = self.ask(&Request::Image { session_id: session_id.into(), name: name.into() }).await?;
        recv.read_to_end(IMAGE_MAX).await.map_err(|e| self.lost(e))
    }

    /// Suit ce qui se passe sur le Mac, depuis `from` si possible. `show` : la session à l'écran.
    pub async fn watch(&self, from: Option<Position>, show: Option<String>) -> Result<(Watch, Shown), LinkError> {
        let (mut send, recv) = self.conn.open_bi().await.map_err(|e| self.lost(e))?;
        wire::send(&mut send, &Request::Watch { from, show }).await.map_err(|e| self.lost(e))?;
        Ok((Watch { conn: self.conn.clone(), recv }, Shown { conn: self.conn.clone(), send }))
    }

    /// Vrai si elle passe tout droit, faux par un relais, rien tant qu'aucun chemin n'est choisi.
    pub fn direct(&self) -> Option<bool> {
        self.conn.paths().iter().find(|p| p.is_selected()).map(|p| p.is_ip())
    }

    /// Attend la fin de la liaison.
    pub async fn closed(&self) -> LinkError {
        let e = self.conn.closed().await;
        self.lost(e)
    }

    pub fn close(&self) {
        self.conn.close(0u32.into(), b"");
    }

    async fn ask(&self, request: &Request) -> Result<(SendStream, RecvStream, Value), LinkError> {
        let (mut send, mut recv) = self.conn.open_bi().await.map_err(|e| self.lost(e))?;
        wire::send(&mut send, request).await.map_err(|e| self.lost(e))?;
        let _ = send.finish();
        match wire::receive(&mut recv, Limit::MAC).await.map_err(|e| self.lost(e))? {
            Some(Answer::Ok(value)) => Ok((send, recv, value)),
            Some(Answer::Error(message)) => Err(LinkError::Failed(message)),
            None => Err(self.lost("pas de réponse")),
        }
    }

    fn lost(&self, e: impl std::fmt::Display) -> LinkError {
        why(&self.conn, e)
    }
}

/// Ce que le Mac raconte.
pub struct Watch {
    conn: Connection,
    recv: RecvStream,
}

impl Watch {
    /// La suite. Attendre jusqu'au bout : interrompue, la lecture perd un message.
    pub async fn next(&mut self) -> Result<Update, LinkError> {
        match wire::receive(&mut self.recv, Limit::MAC).await {
            Ok(Some(update)) => Ok(update),
            Ok(None) => Err(why(&self.conn, "suivi terminé")),
            Err(e) => Err(why(&self.conn, e)),
        }
    }
}

/// Ce que le téléphone montre. Le lâcher arrête le suivi.
pub struct Shown {
    conn: Connection,
    send: SendStream,
}

impl Shown {
    pub async fn show(&mut self, session: Option<String>) -> Result<(), LinkError> {
        wire::send(&mut self.send, &Show { session }).await.map_err(|e| why(&self.conn, e))
    }
}

async fn greet(conn: &Connection, hello: &Hello) -> Result<Welcome, WireError> {
    let lost = |e: ConnectionError| WireError::Malformed(e.to_string());
    let (mut send, mut recv) = conn.open_bi().await.map_err(lost)?;
    wire::send(&mut send, hello).await?;
    let _ = send.finish();
    wire::receive(&mut recv, Limit::MAC).await?.ok_or_else(|| WireError::Malformed("pas de réponse".into()))
}

/// Si le Mac a fermé en disant pourquoi, c'est cette raison qui compte, pas l'erreur de lecture.
fn why(conn: &Connection, e: impl std::fmt::Display) -> LinkError {
    if let Some(ConnectionError::ApplicationClosed(close)) = conn.close_reason()
        && let Some(refusal) = Refusal::from_code(close.error_code.into_inner())
    {
        return LinkError::Refused(refusal);
    }
    LinkError::Lost(e.to_string())
}
