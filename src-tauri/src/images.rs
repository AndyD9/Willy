//! Images renvoyées par les outils (capture d'un connecteur MCP, d'un agent CLI) : gardées dans le
//! dossier de données, une par fichier et un dossier par session, pour que le fil les affiche.
//! Un modèle qui lit les images les reçoit avec le résultat de l'outil (`Encoded`), tout comme une
//! image ouverte avec `read_file` ; les autres n'en reçoivent que la mention en texte.

use anyhow::{bail, Context, Result};
use base64::Engine;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Au plus tant d'images gardées pour un même résultat d'outil.
pub const MAX_PER_RESULT: usize = 8;
/// Taille maximale d'une image, encodée en base64 (environ 15 Mo décodée).
const MAX_BASE64: usize = 20_000_000;
/// Place que les images d'une session peuvent prendre sur le disque ; au-delà, les suivantes ne sont plus gardées.
const MAX_SESSION_BYTES: u64 = 500_000_000;

/// Une image reçue d'un outil, pas encore écrite : le nom de son futur fichier et son contenu.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub name: String,
    /// Contenu en base64, tel que l'outil l'a envoyé.
    pub data: String,
}

/// Une image prête à partir dans une requête au modèle.
#[derive(Debug, Clone, PartialEq)]
pub struct Encoded {
    pub mime: &'static str,
    /// Contenu en base64.
    pub data: String,
}

impl Encoded {
    pub fn data_url(&self) -> String {
        format!("data:{};base64,{}", self.mime, self.data)
    }
}

/// Type d'une image d'après l'extension de son fichier ; None pour un format que Willy ne garde pas.
pub fn mime_of(path: &Path) -> Option<&'static str> {
    Some(match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => return None,
    })
}

/// Côté long, en pixels, d'une image envoyée au modèle, selon la finesse choisie dans les réglages
/// ("low", "high", sinon normale). Au-delà, l'image est réduite avant l'envoi.
pub fn max_side(detail: &str) -> u32 {
    match detail {
        "low" => 1024,
        "high" => 2576,
        _ => 1568,
    }
}

/// Estimation des tokens d'une image de cette taille : un token par pavé de 28 px, plafonné comme
/// le font les serveurs (Qwen-VL et proches ; le budget de contexte recale ce chiffre sur ce que
/// le serveur compte vraiment).
pub fn tokens_for(width: u32, height: u32) -> u32 {
    (width.div_ceil(28) * height.div_ceil(28)).clamp(64, 4096)
}

/// Estimation pour une image dont on ne sait pas lire la taille.
const UNKNOWN_TOKENS: u32 = 2000;

/// La taille d'une image une fois ramenée à `max` pixels de côté long.
fn fitted(width: u32, height: u32, max: u32) -> (u32, u32) {
    let long = width.max(height);
    if long <= max {
        return (width, height);
    }
    let scale = |v: u32| ((v as u64 * max as u64).div_ceil(long as u64) as u32).max(1);
    (scale(width), scale(height))
}

fn size_of(bytes: &[u8]) -> Option<(u32, u32)> {
    image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()
}

/// Nom du fichier qui garde la version réduite d'une image : refaite une fois, relue ensuite à
/// l'identique (le cache du serveur de modèles reconnaît la même image).
fn reduced_name(name: &str, max: u32) -> String {
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, "png"));
    format!("m{max}-{stem}.{}", if ext == "jpg" { "jpg" } else { "png" })
}

/// L'image d'origine dont un fichier du dossier est la version réduite ; lui-même sinon.
fn source_stem(file: &str) -> &str {
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    match stem.strip_prefix('m').and_then(|r| r.split_once('-')) {
        Some((max, source)) if !max.is_empty() && max.bytes().all(|b| b.is_ascii_digit()) => source,
        _ => stem,
    }
}

/// Une image gardée pour la session, encodée pour le modèle et réduite à `max` pixels de côté
/// long. None si elle a disparu. Décode et écrit sur le disque : à appeler hors du fil asynchrone.
pub fn encoded(data_dir: &Path, session_id: &str, name: &str, max: u32) -> Option<Encoded> {
    let encode = |mime, bytes: Vec<u8>| Some(Encoded { mime, data: base64::engine::general_purpose::STANDARD.encode(bytes) });
    let bytes = read(data_dir, session_id, name).ok()?;
    let original = || encode(mime_of(Path::new(name))?, bytes.clone());
    let Some((width, height)) = size_of(&bytes) else { return original() };
    if width.max(height) <= max {
        return original();
    }
    let small = reduced_name(name, max);
    let mime = mime_of(Path::new(&small))?;
    if let Ok(done) = read(data_dir, session_id, &small) {
        return encode(mime, done);
    }
    let Ok(picture) = image::load_from_memory(&bytes) else { return original() };
    let (w, h) = fitted(width, height, max);
    let picture = picture.resize_exact(w, h, image::imageops::FilterType::CatmullRom);
    let mut out = std::io::Cursor::new(Vec::new());
    let format = if mime == "image/jpeg" { image::ImageFormat::Jpeg } else { image::ImageFormat::Png };
    let picture = if format == image::ImageFormat::Jpeg { image::DynamicImage::ImageRgb8(picture.to_rgb8()) } else { picture };
    if picture.write_to(&mut out, format).is_err() {
        return original();
    }
    // Sans place pour la garder, elle sera refaite à la prochaine requête.
    std::fs::write(dir(data_dir, session_id).join(&small), out.get_ref()).ok();
    encode(mime, out.into_inner())
}

/// Tokens que coûteront au modèle ces images de la session, telles qu'elles lui seront envoyées.
pub fn cost(data_dir: &Path, session_id: &str, names: &[String], max: u32) -> u32 {
    names
        .iter()
        .map(|name| {
            let size = read(data_dir, session_id, name).ok().and_then(|b| size_of(&b));
            size.map_or(UNKNOWN_TOKENS, |(w, h)| {
                let (w, h) = fitted(w, h, max);
                tokens_for(w, h)
            })
        })
        .sum()
}

fn extension(mime: &str) -> Option<&'static str> {
    Some(match mime {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => return None,
    })
}

impl Picture {
    /// None pour un format que Willy n'affiche pas, ou une image vide ou trop lourde.
    pub fn new(mime: &str, data: &str) -> Option<Picture> {
        let ext = extension(mime)?;
        if data.is_empty() || data.len() > MAX_BASE64 {
            return None;
        }
        Some(Picture { name: format!("{}.{ext}", uuid::Uuid::new_v4().simple()), data: data.to_string() })
    }

    /// Une image lue sur le disque (`read_file` sur un PNG, un JPEG…).
    pub fn from_file(path: &Path) -> Result<Picture> {
        let mime = mime_of(path).context("format d'image non pris en charge")?;
        let bytes = std::fs::read(path)?;
        Picture::new(mime, &base64::engine::general_purpose::STANDARD.encode(bytes)).context("image vide ou trop lourde (15 Mo au plus)")
    }
}

/// Un PNG d'un pixel, pour les tests.
#[cfg(test)]
pub const PIXEL: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

fn dir(data_dir: &Path, session_id: &str) -> PathBuf {
    data_dir.join("images").join(session_id)
}

/// Un nom produit par `Picture::new`, et rien d'autre : pas de chemin qui sortirait du dossier.
fn checked(name: &str) -> Result<&str> {
    let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') && !name.contains("..");
    if !plain {
        bail!("nom d'image invalide");
    }
    Ok(name)
}

/// Écrit les images de la session et renvoie les noms de celles qui ont pu l'être.
pub fn keep(data_dir: &Path, session_id: &str, pictures: &[Picture]) -> Vec<String> {
    let dir = dir(data_dir, session_id);
    let mut used: u64 = files(&dir).iter().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum();
    pictures
        .iter()
        .filter_map(|p| {
            let bytes = base64::engine::general_purpose::STANDARD.decode(p.data.trim()).ok()?;
            used += bytes.len() as u64;
            if used > MAX_SESSION_BYTES {
                return None;
            }
            std::fs::create_dir_all(&dir).ok()?;
            std::fs::write(dir.join(checked(&p.name).ok()?), bytes).ok()?;
            Some(p.name.clone())
        })
        .collect()
}

pub fn read(data_dir: &Path, session_id: &str, name: &str) -> Result<Vec<u8>> {
    let path = dir(data_dir, checked(session_id)?).join(checked(name)?);
    std::fs::read(&path).with_context(|| format!("image introuvable : {name}"))
}

fn files(dir: &Path) -> Vec<std::fs::DirEntry> {
    std::fs::read_dir(dir).map(|d| d.flatten().collect()).unwrap_or_default()
}

/// Copie les images d'une session vers une autre (une bifurcation cite les mêmes).
pub fn copy_all(data_dir: &Path, from: &str, to: &str) {
    let (src, dst) = (dir(data_dir, from), dir(data_dir, to));
    for file in files(&src) {
        if std::fs::create_dir_all(&dst).is_ok() {
            std::fs::copy(file.path(), dst.join(file.file_name())).ok();
        }
    }
}

/// Supprime les images de la session que plus aucun message ne cite (messages retirés du fil),
/// et leurs versions réduites.
pub fn prune(data_dir: &Path, session_id: &str, cited: &HashSet<String>) {
    let cited: HashSet<&str> = cited.iter().map(|name| source_stem(name)).collect();
    for file in files(&dir(data_dir, session_id)) {
        if !cited.contains(source_stem(file.file_name().to_string_lossy().as_ref())) {
            std::fs::remove_file(file.path()).ok();
        }
    }
}

/// Supprime les images d'une session (supprimée).
pub fn forget(data_dir: &Path, session_id: &str) {
    std::fs::remove_dir_all(dir(data_dir, session_id)).ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn an_image_is_kept_read_back_and_removed_with_its_session() {
        let dir = temp();
        let picture = Picture::new("image/png", PIXEL).unwrap();
        let names = keep(&dir, "s1", std::slice::from_ref(&picture));
        assert_eq!(names, vec![picture.name.clone()]);
        assert!(picture.name.ends_with(".png"));
        let bytes = read(&dir, "s1", &names[0]).unwrap();
        assert_eq!(&bytes[1..4], b"PNG");

        forget(&dir, "s1");
        assert!(read(&dir, "s1", &names[0]).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn images_no_longer_cited_are_pruned() {
        let dir = temp();
        let (a, b) = (Picture::new("image/png", PIXEL).unwrap(), Picture::new("image/png", PIXEL).unwrap());
        keep(&dir, "s1", &[a.clone(), b.clone()]);
        prune(&dir, "s1", &HashSet::from([a.name.clone()]));
        assert!(read(&dir, "s1", &a.name).is_ok());
        assert!(read(&dir, "s1", &b.name).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Une grande image part réduite au modèle, une fois pour toutes ; son coût suit sa taille
    /// d'envoi, et sa version réduite disparaît avec elle.
    #[test]
    fn a_large_picture_is_reduced_once_for_the_model() {
        let dir = temp();
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(2800, 1400).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let big = Picture::new("image/png", &base64::engine::general_purpose::STANDARD.encode(png.get_ref())).unwrap();
        let small = Picture::new("image/png", PIXEL).unwrap();
        let names = keep(&dir, "s1", &[big.clone(), small.clone()]);

        let sent = encoded(&dir, "s1", &big.name, 1400).unwrap();
        let bytes = base64::engine::general_purpose::STANDARD.decode(&sent.data).unwrap();
        assert_eq!((sent.mime, size_of(&bytes)), ("image/png", Some((1400, 700))));
        // Relue telle quelle la fois suivante : la même image pour le cache du serveur.
        assert_eq!(read(&dir, "s1", &reduced_name(&big.name, 1400)).unwrap(), bytes);
        assert_eq!(encoded(&dir, "s1", &big.name, 1400), Some(sent));
        // Une image déjà assez petite part telle quelle.
        assert_eq!(encoded(&dir, "s1", &small.name, 1400).unwrap().data, PIXEL);

        assert_eq!(cost(&dir, "s1", &names, 1400), tokens_for(1400, 700) + tokens_for(1, 1));
        assert_eq!((tokens_for(1400, 700), tokens_for(1, 1), tokens_for(9000, 9000)), (1250, 64, 4096));
        assert_eq!((max_side("low"), max_side(""), max_side("high")), (1024, 1568, 2576));

        prune(&dir, "s1", &HashSet::from([small.name.clone()]));
        assert!(read(&dir, "s1", &reduced_name(&big.name, 1400)).is_err() && read(&dir, "s1", &small.name).is_ok());
        prune(&dir, "s1", &HashSet::from([big.name.clone()]));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn unknown_formats_and_broken_data_are_left_out() {
        assert!(Picture::new("image/svg+xml", PIXEL).is_none());
        assert!(Picture::new("image/png", "").is_none());
        let dir = temp();
        let broken = Picture { name: "a.png".into(), data: "pas du base64 !".into() };
        assert!(keep(&dir, "s1", &[broken]).is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_name_cannot_leave_the_session_folder() {
        let dir = temp();
        assert!(read(&dir, "s1", "../t.db").is_err());
        assert!(read(&dir, "..", "a.png").is_err());
        assert!(read(&dir, "s1", "").is_err());
        std::fs::remove_dir_all(&dir).ok();
    }
}
