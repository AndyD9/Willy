//! Ce que dit le QR code montré par le Mac.

use iroh::EndpointId;
use sha2::{Digest, Sha256};
use std::fmt;
use std::str::FromStr;

/// `willy://telephone/<clé du Mac>/<code>`. La clé dit à qui se relier, et suffit à être sûr que
/// c'est bien lui ; le code prouve au Mac que le téléphone a vu son écran.
#[derive(Clone, Debug, PartialEq)]
pub struct Invitation {
    pub mac: EndpointId,
    pub code: String,
}

const PREFIX: &str = "willy://telephone/";

impl fmt::Display for Invitation {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{PREFIX}{}/{}", self.mac, self.code)
    }
}

#[derive(Debug, PartialEq, thiserror::Error)]
#[error("ce n'est pas un code de Willy")]
pub struct NotAnInvitation;

impl FromStr for Invitation {
    type Err = NotAnInvitation;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (mac, code) = text.trim().strip_prefix(PREFIX).and_then(|t| t.split_once('/')).ok_or(NotAnInvitation)?;
        let mac = mac.parse().map_err(|_| NotAnInvitation)?;
        if code.is_empty() || !code.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(NotAnInvitation);
        }
        Ok(Invitation { mac, code: code.into() })
    }
}

/// Six chiffres tirés des deux clés, affichés sur le téléphone et sur le Mac pendant la confirmation.
/// Quelqu'un qui aurait photographié le QR code et appelé le premier, sous le même nom, en montre
/// d'autres.
pub fn check_number(mac: &EndpointId, phone: &EndpointId) -> String {
    let hash = Sha256::new().chain_update(b"willy/telephone").chain_update(mac.as_bytes()).chain_update(phone.as_bytes()).finalize();
    let n = u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]]) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_screens_show_the_same_number_for_the_same_keys_only() {
        let [mac, phone, other] = std::array::from_fn(|n| iroh::SecretKey::from_bytes(&[n as u8 + 1; 32]).public());
        assert_eq!(check_number(&mac, &phone), check_number(&mac, &phone));
        assert_ne!(check_number(&mac, &phone), check_number(&mac, &other));
        assert_eq!(check_number(&mac, &phone).len(), 7);
    }

    #[test]
    fn an_invitation_reads_back() {
        let one = Invitation { mac: iroh::SecretKey::generate().public(), code: "a1b2".into() };
        assert_eq!(one.to_string().parse(), Ok(one.clone()));
        let mac = one.mac;
        for text in [
            "",
            "https://exemple.fr",
            "willy://telephone/abc/a1",
            &format!("{PREFIX}{mac}"),
            &format!("{PREFIX}{mac}/"),
            &format!("{PREFIX}{mac}/a/b"),
        ] {
            assert_eq!(text.parse::<Invitation>(), Err(NotAnInvitation), "{text}");
        }
    }
}
