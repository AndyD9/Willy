//! Un message sur un flux : sa longueur (4 octets), sa forme (1 octet), puis du JSON, compressé ou non.

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use iroh::endpoint::{ReadExactError, RecvStream, SendStream, WriteError};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::io::{Read, Write};

const PLAIN: u8 = 0;
const PACKED: u8 = 1;
/// En dessous, compresser ne gagne rien.
const WORTH_PACKING: usize = 1024;

/// Ce qu'on accepte de recevoir.
#[derive(Clone, Copy)]
pub struct Limit {
    /// Taille au plus, une fois décompressé.
    bytes: usize,
    packed: bool,
}

impl Limit {
    /// Présentation d'un téléphone qu'on ne connaît pas encore.
    pub const HELLO: Limit = Limit { bytes: 4 * 1024, packed: false };
    /// D'un téléphone : des demandes courtes, jamais compressées, pour qu'il ne puisse pas faire
    /// gonfler un petit message dans la mémoire du Mac.
    pub const PHONE: Limit = Limit { bytes: 1024 * 1024, packed: false };
    /// Du Mac : une longue conversation tient en un message.
    pub const MAC: Limit = Limit { bytes: 64 * 1024 * 1024, packed: true };
}

#[derive(Debug, thiserror::Error)]
pub enum WireError {
    #[error("liaison coupée : {0}")]
    Read(#[from] ReadExactError),
    #[error("liaison coupée : {0}")]
    Write(#[from] WriteError),
    #[error("message trop grand")]
    TooLong,
    #[error("message incompréhensible : {0}")]
    Malformed(String),
}

pub async fn send(stream: &mut SendStream, value: &impl Serialize) -> Result<(), WireError> {
    write(stream, PLAIN, &json(value)?).await
}

/// Compresse si ça vaut la peine. Seul le Mac envoie ainsi (voir `Limit`).
pub async fn send_packed(stream: &mut SendStream, value: &impl Serialize) -> Result<(), WireError> {
    let body = json(value)?;
    if body.len() < WORTH_PACKING {
        return write(stream, PLAIN, &body).await;
    }
    let packed = pack(&body).map_err(|e| WireError::Malformed(e.to_string()))?;
    write(stream, PACKED, &packed).await
}

/// Le message suivant, ou rien si le flux s'est terminé proprement. Interrompre l'attente perd le
/// début du message : ne pas l'appeler dans un `select!` répété.
pub async fn receive<T: DeserializeOwned>(stream: &mut RecvStream, limit: Limit) -> Result<Option<T>, WireError> {
    let mut head = [0u8; 5];
    match stream.read_exact(&mut head).await {
        Err(ReadExactError::FinishedEarly(0)) => return Ok(None),
        other => other?,
    }
    let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
    if len > limit.bytes {
        return Err(WireError::TooLong);
    }
    let mut body = vec![0u8; len];
    stream.read_exact(&mut body).await?;
    let body = match head[4] {
        PLAIN => body,
        PACKED if limit.packed => unpack(&body, limit.bytes)?,
        form => return Err(WireError::Malformed(format!("forme {form}"))),
    };
    serde_json::from_slice(&body).map(Some).map_err(|e| WireError::Malformed(e.to_string()))
}

fn json(value: &impl Serialize) -> Result<Vec<u8>, WireError> {
    serde_json::to_vec(value).map_err(|e| WireError::Malformed(e.to_string()))
}

async fn write(stream: &mut SendStream, form: u8, body: &[u8]) -> Result<(), WireError> {
    let len = u32::try_from(body.len()).map_err(|_| WireError::TooLong)?;
    let mut head = [0u8; 5];
    head[..4].copy_from_slice(&len.to_be_bytes());
    head[4] = form;
    stream.write_all(&head).await?;
    Ok(stream.write_all(body).await?)
}

fn pack(body: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(body)?;
    encoder.finish()
}

fn unpack(body: &[u8], max: usize) -> Result<Vec<u8>, WireError> {
    let mut out = Vec::new();
    DeflateDecoder::new(body).take(max as u64 + 1).read_to_end(&mut out).map_err(|e| WireError::Malformed(e.to_string()))?;
    if out.len() > max { Err(WireError::TooLong) } else { Ok(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packing_gives_the_same_bytes_back_within_the_limit() {
        let body = "un texte qui se répète ".repeat(1000).into_bytes();
        let packed = pack(&body).unwrap();
        assert!(packed.len() < body.len() / 10);
        assert_eq!(unpack(&packed, body.len()).unwrap(), body);
        assert!(matches!(unpack(&packed, body.len() - 1), Err(WireError::TooLong)));
        assert!(unpack(b"\xff\xffpas du deflate", 100).is_err());
    }
}
