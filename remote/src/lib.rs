//! Liaison entre Willy sur le Mac et un téléphone : ce que les deux se disent, et comment.
//! Le Mac répond (`src-tauri/src/remote/`), le téléphone demande (`phone.rs`).
//!
//! Chacun a une clé, et la liaison est chiffrée de l'une à l'autre (iroh, QUIC) : un relais qui la
//! transporte ne peut pas la lire. Le premier flux sert à se présenter (`Hello`, `Welcome`). Ensuite
//! chaque flux ouvert par le téléphone porte une demande (`Request`) : une commande et sa réponse,
//! une image, ou le suivi de ce qui se passe, qui dure autant que la liaison.
//!
//! - `protocol.rs` : les messages, et la liste fermée des commandes ;
//! - `pairing.rs` : ce que dit le QR code ;
//! - `wire.rs` : un message sur un flux ;
//! - `phone.rs` : le côté du téléphone.

pub mod pairing;
pub mod phone;
pub mod protocol;
pub mod wire;

pub use iroh;
use iroh::endpoint::{BindError, QuicTransportConfig, presets};
use iroh::{Endpoint, EndpointAddr, RelayMode, SecretKey, TransportAddr};
use std::time::Duration;

/// Nom du protocole, présenté à l'ouverture de la liaison. Le numéro de version est dans `Hello` :
/// deux versions qui ne s'entendent pas peuvent ainsi dire laquelle mettre à jour.
pub const ALPN: &[u8] = b"willy/remote";

/// D'où l'on peut être joint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reach {
    /// De partout, par iroh : en direct si possible, sinon par un relais.
    Internet,
    /// De cette machine seulement, sans rien publier : les tests.
    ThisMachine,
}

/// Sans nouvelles pendant ce temps, l'autre est parti : trois battements d'iroh manqués (un toutes les
/// 5 s). Au-delà, le téléphone montrerait comme en cours un travail qui ne l'est plus.
const SILENCE: Duration = Duration::from_secs(15);

/// Ouvre le point de liaison de cette clé. Le Mac y attend les téléphones, un téléphone s'en sert
/// pour appeler.
pub async fn bind(key: SecretKey, reach: Reach) -> Result<Endpoint, BindError> {
    let builder = match reach {
        Reach::Internet => Endpoint::builder(presets::N0),
        Reach::ThisMachine => Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled),
    };
    let idle = SILENCE.try_into().expect("durée permise par QUIC");
    let transport = QuicTransportConfig::builder().max_idle_timeout(Some(idle)).build();
    builder.secret_key(key).alpns(vec![ALPN.to_vec()]).transport_config(transport).bind().await
}

/// Adresse d'un point de liaison ouvert sur cette machine (`Reach::ThisMachine`).
pub fn local_addr(endpoint: &Endpoint) -> EndpointAddr {
    let ports = endpoint.bound_sockets().into_iter().filter(|a| a.is_ipv4());
    EndpointAddr::from_parts(endpoint.id(), ports.map(|a| TransportAddr::Ip(([127, 0, 0, 1], a.port()).into())))
}

/// Une clé secrète en texte, pour un trousseau. Se relit avec `parse`.
pub fn key_text(key: &SecretKey) -> String {
    key.to_bytes().iter().map(|b| format!("{b:02x}")).collect()
}
