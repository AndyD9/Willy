//! Willy depuis un téléphone (docs/PLAN-mobile.md) : le côté du Mac. La bibliothèque `remote/` à la
//! racine du dépôt dit ce qui s'échange, et porte le côté du téléphone.
//!
//! Rien n'écoute tant qu'aucun téléphone n'a été ajouté. Ensuite seules les clés des téléphones
//! ajoutés sont acceptées, pour une liste fermée de commandes (`willy_remote::protocol::Command`).
//!
//! - ici : les téléphones connus, l'ajout d'un nouveau, l'allumage et l'extinction ;
//! - `link.rs` : une liaison, de la présentation à la fin ;
//! - `commands.rs` : les commandes permises, confiées aux mêmes fonctions que celles de la fenêtre ;
//! - `recent.rs` : ce que montre son accueil ;
//! - `watch.rs` : ce que le téléphone voit passer.

mod commands;
mod link;
mod recent;
#[cfg(test)]
mod tests;
mod watch;

use crate::clock::now_secs;
use crate::state::AppState;
use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;
use willy_remote::iroh::endpoint::Connection;
use willy_remote::iroh::{Endpoint, SecretKey, Watcher as _};
use willy_remote::pairing::{Invitation, check_number};
use willy_remote::protocol::Refusal;
use willy_remote::{Reach, bind};

/// L'app mobile n'est pas encore publiée : d'ici là, seules les versions de développement proposent
/// d'ajouter un téléphone, et une version publiée n'écoute jamais.
const AVAILABLE: bool = cfg!(debug_assertions);

/// Durée de vie d'un QR code, et temps laissé pour confirmer ensuite sur le Mac.
const INVITATION: Duration = Duration::from_secs(120);
/// Temps laissé au Mac pour devenir joignable avant de montrer un QR code.
const ONLINE: Duration = Duration::from_secs(10);

/// Dans la base : les téléphones ajoutés. Leur clé publique n'est pas un secret.
const PHONES_KEY: &str = "phones";
/// Dans le trousseau : la clé de ce Mac.
const SECRET_KEY: &str = "remote:key";

/// Un téléphone ajouté.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Phone {
    key: String,
    name: String,
    /// Secondes depuis 1970.
    added: u64,
    /// Dernière fois qu'il était relié.
    seen: u64,
}

struct Invited {
    id: u64,
    code: String,
}

/// Un téléphone a lu le QR code et attend la réponse de l'utilisateur.
struct Asking {
    key: String,
    name: String,
    answer: oneshot::Sender<bool>,
}

struct Link {
    id: u64,
    key: String,
    conn: Connection,
}

#[derive(Default)]
struct Inner {
    endpoint: Option<Endpoint>,
    invited: Option<Invited>,
    asking: Option<Asking>,
    links: Vec<Link>,
    /// Numérote les invitations et les liaisons.
    next: u64,
    /// Pourquoi la liaison n'a pas pu s'ouvrir.
    error: Option<String>,
}

impl Inner {
    fn next(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
}

#[derive(Default)]
pub struct Service {
    /// Tient aussi la liste des téléphones en base : un téléphone retiré ne peut pas être accepté
    /// au même moment.
    inner: Mutex<Inner>,
    /// Messages déjà reçus des téléphones : coupé avant d'avoir la réponse, un téléphone renvoie le sien.
    received: Mutex<VecDeque<String>>,
    /// Un allumage ou une extinction à la fois.
    switching: tokio::sync::Mutex<()>,
}

/// Les téléphones connus. À appeler sous le verrou de `Service::inner` avant de les modifier.
fn phones(state: &AppState) -> Result<Vec<Phone>> {
    let Some(text) = state.store.kv_get(PHONES_KEY)? else { return Ok(vec![]) };
    serde_json::from_str(&text).context("liste des téléphones illisible")
}

fn save(state: &AppState, phones: &[Phone]) -> Result<()> {
    state.store.kv_set(PHONES_KEY, &serde_json::to_string(phones)?)
}

/// Prévient la fenêtre : la section « Téléphone » des réglages se relit.
fn changed(state: &AppState) {
    state.signal("phones", "");
}

/// Ouvre ou ferme la liaison selon qu'un téléphone est ajouté, ou en train de l'être.
pub async fn apply(state: &Arc<AppState>) {
    let service = &state.remote;
    let _one = service.switching.lock().await;
    let known = match phones(state) {
        Ok(l) => !l.is_empty(),
        Err(e) => return service.inner.lock().unwrap().error = Some(format!("{e:#}")),
    };
    let (wanted, open) = {
        let mut inner = service.inner.lock().unwrap();
        let wanted = AVAILABLE && (known || inner.invited.is_some() || inner.asking.is_some());
        (wanted, if wanted { inner.endpoint.clone() } else { inner.endpoint.take() })
    };
    match (wanted, open) {
        (true, None) => {
            let opened = open_endpoint(known).await;
            let mut inner = service.inner.lock().unwrap();
            match opened {
                Ok(endpoint) => {
                    inner.error = None;
                    inner.endpoint = Some(endpoint.clone());
                    tokio::spawn(link::accept(state.clone(), endpoint));
                }
                Err(e) => inner.error = Some(format!("{e:#}")),
            }
        }
        (false, Some(endpoint)) => endpoint.close().await,
        _ => {}
    }
}

#[cfg(not(test))]
async fn open_endpoint(known: bool) -> Result<Endpoint> {
    // Le trousseau peut faire attendre l'utilisateur.
    let key = tokio::task::spawn_blocking(move || own_key(&crate::secrets::store(), known)).await??;
    bind(key, Reach::Internet).await.context("liaison impossible")
}

/// Les tests ne touchent ni au réseau ni au trousseau.
#[cfg(test)]
async fn open_endpoint(_known: bool) -> Result<Endpoint> {
    Ok(bind(SecretKey::generate(), Reach::ThisMachine).await?)
}

/// La clé de ce Mac, créée au premier téléphone. Si elle manque alors que des téléphones la
/// connaissent, le trousseau est fermé ou a été vidé : une clé neuve les perdrait tous sans le dire.
fn own_key(store: &crate::secrets::SecretStore, known: bool) -> Result<SecretKey> {
    if let Some(text) = store.get(SECRET_KEY) {
        return text.parse().context("clé de ce Mac illisible dans le trousseau");
    }
    if known {
        bail!(
            "La clé de ce Mac n'est pas lisible dans le trousseau. Autorise son accès et relance Willy, ou retire les téléphones pour les ajouter de nouveau."
        );
    }
    let key = SecretKey::generate();
    store.put(SECRET_KEY, &willy_remote::key_text(&key))?;
    Ok(key)
}

/// Ce que montrent les réglages.
#[derive(Serialize)]
pub struct Info {
    available: bool,
    /// Joignable d'ailleurs.
    online: bool,
    error: Option<String>,
    phones: Vec<PhoneInfo>,
    /// Un QR code est valable en ce moment.
    inviting: bool,
    asking: Option<AskingInfo>,
}

#[derive(Serialize)]
struct PhoneInfo {
    #[serde(flatten)]
    phone: Phone,
    linked: bool,
}

#[derive(Serialize)]
struct AskingInfo {
    key: String,
    name: String,
    /// Nombre que le téléphone affiche aussi : le nom, lui, est choisi par celui qui appelle.
    number: String,
}

pub fn info(state: &AppState) -> Result<Info> {
    let inner = state.remote.inner.lock().unwrap();
    let linked = |phone: Phone| PhoneInfo { linked: inner.links.iter().any(|l| l.key == phone.key), phone };
    Ok(Info {
        available: AVAILABLE,
        online: inner.endpoint.as_ref().is_some_and(|e| e.home_relay_status().get().iter().any(|r| r.is_connected())),
        error: inner.error.clone(),
        phones: phones(state)?.into_iter().map(linked).collect(),
        inviting: inner.invited.is_some(),
        asking: inner.asking.as_ref().zip(inner.endpoint.as_ref()).and_then(|(a, mac)| {
            let number = check_number(&mac.id(), &a.key.parse().ok()?);
            Some(AskingInfo { key: a.key.clone(), name: a.name.clone(), number })
        }),
    })
}

/// De quoi ajouter un téléphone.
#[derive(Serialize)]
pub struct Invite {
    /// Ce que dit le QR code, à coller là où il n'y a pas d'appareil photo (simulateur).
    pub link: String,
    /// Le QR code : son côté, en carrés, et le tracé SVG de ses carrés noirs.
    size: i32,
    path: String,
    seconds: u64,
}

/// Prépare l'ajout d'un téléphone ; un QR code montré avant ne vaut plus rien.
pub async fn invite(state: &Arc<AppState>) -> Result<Invite> {
    if !AVAILABLE {
        bail!("L'app mobile de Willy n'est pas encore disponible.");
    }
    let code = uuid::Uuid::new_v4().simple().to_string();
    let id = {
        let mut inner = state.remote.inner.lock().unwrap();
        let id = inner.next();
        inner.invited = Some(Invited { id, code: code.clone() });
        id
    };
    apply(state).await;
    let endpoint = state.remote.inner.lock().unwrap().endpoint.clone();
    let reachable = match &endpoint {
        Some(e) => cfg!(test) || tokio::time::timeout(ONLINE, e.online()).await.is_ok(),
        None => false,
    };
    let Some(endpoint) = endpoint.filter(|_| reachable) else {
        let why = state.remote.inner.lock().unwrap().error.clone();
        expire(state, id).await;
        bail!(why.unwrap_or_else(|| "Ce Mac n'est pas joignable par Internet pour l'instant.".into()));
    };
    let expiring = state.clone();
    tokio::spawn(async move {
        tokio::time::sleep(INVITATION).await;
        expire(&expiring, id).await;
    });
    changed(state);
    let link = Invitation { mac: endpoint.id(), code }.to_string();
    let (size, path) = qr(&link)?;
    Ok(Invite { link, size, path, seconds: INVITATION.as_secs() })
}

fn qr(text: &str) -> Result<(i32, String)> {
    use qrcodegen::{QrCode, QrCodeEcc};
    let code = QrCode::encode_text(text, QrCodeEcc::Medium).context("QR code impossible")?;
    let size = code.size();
    let dark = (0..size).flat_map(|y| (0..size).map(move |x| (x, y))).filter(|(x, y)| code.get_module(*x, *y));
    Ok((size, dark.map(|(x, y)| format!("M{x} {y}h1v1h-1z")).collect()))
}

/// Cette invitation ne vaut plus rien, si elle n'a pas déjà servi ou été remplacée.
async fn expire(state: &Arc<AppState>, id: u64) {
    let expired = state.remote.inner.lock().unwrap().invited.take_if(|i| i.id == id).is_some();
    if expired {
        changed(state);
        apply(state).await;
    }
}

/// L'utilisateur renonce à ajouter un téléphone ; celui qui attendait sa réponse est refusé.
pub async fn cancel_invite(state: &Arc<AppState>) {
    {
        let mut inner = state.remote.inner.lock().unwrap();
        inner.invited = None;
        // Lâcher `answer` vaut refus (voir `link::confirmed`).
        inner.asking = None;
    }
    changed(state);
    apply(state).await;
}

pub fn answer(state: &AppState, key: &str, accept: bool) {
    let asking = state.remote.inner.lock().unwrap().asking.take_if(|a| a.key == key);
    if let Some(asking) = asking {
        let _ = asking.answer.send(accept);
    }
}

/// Retire un téléphone : sa liaison est coupée aussitôt, et il ne peut plus en ouvrir.
pub async fn remove(state: &Arc<AppState>, key: &str) -> Result<()> {
    {
        let mut inner = state.remote.inner.lock().unwrap();
        // Coupé d'abord : une base illisible n'y change rien.
        inner.links.retain(|l| {
            if l.key == key {
                link::cut(&l.conn, Refusal::Removed);
            }
            l.key != key
        });
        let mut list = phones(state)?;
        list.retain(|p| p.key != key);
        save(state, &list)?;
    }
    changed(state);
    apply(state).await;
    Ok(())
}

/// Willy se ferme : les téléphones le savent tout de suite au lieu d'attendre.
pub fn close(state: &AppState) {
    let endpoint = {
        let mut inner = state.remote.inner.lock().unwrap();
        for link in inner.links.drain(..) {
            link::cut(&link.conn, Refusal::Closing);
        }
        inner.endpoint.take()
    };
    if let Some(endpoint) = endpoint {
        let closing = async { tokio::time::timeout(Duration::from_secs(1), endpoint.close()).await };
        let _ = tauri::async_runtime::block_on(closing);
    }
}

/// Ajoute un téléphone confirmé par l'utilisateur.
fn add(state: &AppState, key: &str, name: &str) -> Result<()> {
    let _held = state.remote.inner.lock().unwrap();
    let mut list = phones(state)?;
    list.retain(|p| p.key != key);
    let now = now_secs();
    list.push(Phone { key: key.into(), name: name.into(), added: now, seen: now });
    save(state, &list)
}

/// Retient qu'un téléphone est ou était relié à l'instant.
fn seen(state: &AppState, list: &mut [Phone], key: &str) {
    if let Some(phone) = list.iter_mut().find(|p| p.key == key) {
        phone.seen = now_secs();
        let _ = save(state, list);
    }
}
