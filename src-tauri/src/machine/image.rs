//! L'image de départ de la machine : Debian 13 « generic » pour arm64, téléchargée une fois,
//! vérifiée, puis décompressée en disque brut (le seul format que lit Virtualization.framework).
//!
//! La version est figée, avec sa somme SHA-512 écrite ici : on ne fait confiance ni au miroir
//! ni à un fichier de sommes téléchargé en même temps. Pour passer à une image plus récente,
//! changer les trois constantes (voir https://cloud.debian.org/images/cloud/trixie/).

use anyhow::{Context, Result, anyhow, bail};
use futures_util::StreamExt;
use sha2::{Digest, Sha512};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

pub const URL: &str =
    "https://cloud.debian.org/images/cloud/trixie/20261209-2687/debian-13-generic-arm64-20261209-2687.tar.xz";
pub const SHA512: &str = "fc4e50c7b4735db6dcc2944f8afb915b4109aa91ca44cd8b885ad6af77d68bcd2e7d36ead59c05c95a5093a54ddf248c2b7a8a41b923a553fa1a5225daca0552";
/// Taille annoncée de l'archive, pour la barre d'avancement si le serveur ne la donne pas.
pub const SIZE: u64 = 301_159_152;
/// Le disque de l'image fait 3 Gio : la machine ne peut pas être plus petite.
pub const MIN_DISK_GB: u32 = 8;

const GIB: u64 = 1 << 30;
const CHUNK: usize = 1 << 20;

/// Télécharge l'archive dans `dest`, en vérifiant sa somme au fil de l'eau. Rien n'est laissé à
/// `dest` si le téléchargement est interrompu ou si la somme ne correspond pas.
pub async fn download(
    http: &reqwest::Client,
    dest: &Path,
    cancel: &CancellationToken,
    progress: impl Fn(u64, u64),
) -> Result<()> {
    let part = dest.with_extension("part");
    let result = fetch(http, &part, cancel, &progress).await;
    match result {
        Ok(()) => Ok(std::fs::rename(&part, dest)?),
        Err(e) => {
            std::fs::remove_file(&part).ok();
            Err(e)
        }
    }
}

async fn fetch(http: &reqwest::Client, part: &Path, cancel: &CancellationToken, progress: &impl Fn(u64, u64)) -> Result<()> {
    let resp = http.get(URL).send().await.context("téléchargement de l'image")?.error_for_status()?;
    let total = resp.content_length().unwrap_or(SIZE);
    let mut file = tokio::fs::File::create(part).await?;
    let mut hasher = Sha512::new();
    let mut done = 0u64;
    let mut stream = resp.bytes_stream();
    loop {
        let chunk = tokio::select! {
            _ = cancel.cancelled() => bail!("téléchargement interrompu"),
            c = stream.next() => c,
        };
        let Some(chunk) = chunk else { break };
        let chunk = chunk.context("téléchargement de l'image")?;
        hasher.update(&chunk);
        file.write_all(&chunk).await?;
        done += chunk.len() as u64;
        progress(done, total);
    }
    file.flush().await?;
    check(&hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn check(sum: &str) -> Result<()> {
    if sum != SHA512 {
        bail!("l'image téléchargée ne correspond pas à la version attendue (somme SHA-512 différente) : elle a été jetée");
    }
    Ok(())
}

/// Sort `disk.raw` de l'archive vers `disk`, en fichier creux, puis l'agrandit à `size_gb`.
/// Bloquant : à lancer hors de la boucle async.
pub fn extract(archive: &Path, disk: &Path, size_gb: u32, cancel: &CancellationToken, progress: impl Fn(u64, u64)) -> Result<()> {
    let part = disk.with_extension("part");
    let result = (|| {
        let reader = lzma_rust2::XzReader::new(BufReader::new(File::open(archive)?), true);
        let mut tar = tar::Archive::new(reader);
        for entry in tar.entries()? {
            let mut entry = entry?;
            if entry.path()?.file_name().is_some_and(|n| n == "disk.raw") {
                let total = entry.header().size()?;
                let mut out = File::create(&part)?;
                sparse_copy(&mut entry, &mut out, total, cancel, &progress)?;
                out.set_len(total.max(size_gb as u64 * GIB))?;
                out.sync_all()?;
                return Ok(());
            }
        }
        Err(anyhow!("pas de disk.raw dans l'archive"))
    })();
    match result {
        Ok(()) => Ok(std::fs::rename(&part, disk)?),
        Err(e) => {
            std::fs::remove_file(&part).ok();
            Err(e)
        }
    }
}

/// Copie en sautant les blocs nuls : sur APFS, ils restent des trous et ne prennent pas de place
/// (le disque de l'image fait 3 Gio, dont moins de la moitié écrite).
fn sparse_copy(r: &mut impl Read, out: &mut File, total: u64, cancel: &CancellationToken, progress: &impl Fn(u64, u64)) -> Result<()> {
    let mut buf = vec![0u8; CHUNK];
    let mut done = 0u64;
    loop {
        if cancel.is_cancelled() {
            bail!("préparation interrompue");
        }
        let n = read_full(r, &mut buf)?;
        if n == 0 {
            break;
        }
        if buf[..n].iter().all(|&b| b == 0) {
            out.seek(SeekFrom::Current(n as i64))?;
        } else {
            out.write_all(&buf[..n])?;
        }
        done += n as u64;
        progress(done, total);
    }
    // Un trou final ne donne pas de taille au fichier : `set_len` la fixe ensuite.
    out.set_len(done)?;
    Ok(())
}

/// Lit jusqu'à remplir `buf` ou atteindre la fin.
fn read_full(r: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

// Les fichiers creux se mesurent en blocs (Unix) ; la machine ne tourne que sur macOS.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    fn temp() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("willy-image-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Une archive .tar.xz qui contient `disk.raw` : 64 Mio, des données au début et à la fin,
    /// des zéros entre les deux (APFS remplit les petits trous, de quelques Mio : il en faut un
    /// grand pour vérifier que le fichier est creux).
    fn archive(dir: &Path) -> (std::path::PathBuf, Vec<u8>) {
        let mut disk = vec![0u8; 64 * CHUNK];
        disk[..5].copy_from_slice(b"debut");
        let end = disk.len() - 3;
        disk[end..].copy_from_slice(b"fin");
        let path = dir.join("image.tar.xz");
        let xz = lzma_rust2::XzWriter::new(File::create(&path).unwrap(), lzma_rust2::XzOptions::with_preset(1)).unwrap();
        let mut tar = tar::Builder::new(xz);
        let mut header = tar::Header::new_gnu();
        header.set_size(disk.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append_data(&mut header, "disk.raw", disk.as_slice()).unwrap();
        tar.into_inner().unwrap().finish().unwrap();
        (path, disk)
    }

    #[test]
    fn disk_is_extracted_sparse_and_grown() {
        let dir = temp();
        let (archive, content) = archive(&dir);
        let disk = dir.join("disk.raw");
        extract(&archive, &disk, MIN_DISK_GB, &CancellationToken::new(), |_, _| {}).unwrap();
        let meta = std::fs::metadata(&disk).unwrap();
        assert_eq!(meta.len(), MIN_DISK_GB as u64 * GIB, "agrandi à la taille demandée");
        assert!(meta.blocks() * 512 < 32 * CHUNK as u64, "les zéros restent des trous : {} octets", meta.blocks() * 512);
        let mut back = vec![0u8; content.len()];
        File::open(&disk).unwrap().read_exact(&mut back).unwrap();
        assert!(back == content, "même contenu");
        assert!(!disk.with_extension("part").exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn interrupted_extraction_leaves_nothing() {
        let dir = temp();
        let (archive, _) = archive(&dir);
        let disk = dir.join("disk.raw");
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(extract(&archive, &disk, MIN_DISK_GB, &cancel, |_, _| {}).is_err());
        assert!(!disk.exists() && !disk.with_extension("part").exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn only_the_pinned_checksum_is_accepted() {
        assert!(check(SHA512).is_ok());
        assert!(check(&hex(&Sha512::digest(b"autre chose"))).is_err());
        assert_eq!(hex(&[0, 15, 255]), "000fff");
    }
}
