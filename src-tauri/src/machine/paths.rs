//! Où vit la machine sur le Mac, et la place qu'elle y prend.

use std::path::{Path, PathBuf};

/// Chemins de la machine.
pub struct Paths {
    pub dir: PathBuf,
}

impl Paths {
    pub fn new(data_dir: &Path) -> Paths {
        Paths { dir: data_dir.join("machine") }
    }
    pub fn config(&self) -> PathBuf {
        self.dir.join("machine.json")
    }
    pub(super) fn archive(&self) -> PathBuf {
        self.dir.join("image.tar.xz")
    }
    pub(super) fn disk(&self) -> PathBuf {
        self.dir.join("disk.raw")
    }
    pub(super) fn system(&self) -> PathBuf {
        self.dir.join("system")
    }
    pub fn memory(&self) -> PathBuf {
        self.dir.join("memoire")
    }
    pub(super) fn state_file(&self, name: &str) -> PathBuf {
        self.system().join(name)
    }
}

/// Le dossier d'échange, partagé avec la machine : `~/Willy/Échange` (nom de l'app, `app_id.rs`).
pub fn exchange_dir() -> PathBuf {
    crate::tools::home_dir().unwrap_or_default().join(crate::app_id::NAME).join("Échange")
}

/// Place libre sur le volume qui contient `path`.
#[cfg(unix)]
pub(super) fn free_space(path: &Path) -> Option<u64> {
    let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0).then(|| s.f_bavail as u64 * s.f_frsize as u64)
}

#[cfg(not(unix))]
pub(super) fn free_space(_: &Path) -> Option<u64> {
    None
}

/// Octets réellement écrits d'un fichier creux (sa taille, hors Unix).
pub(super) fn allocated(path: &Path) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(path).map(|m| m.blocks() * 512).unwrap_or(0)
    }
    #[cfg(not(unix))]
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn free_space_is_read() {
        assert!(free_space(&std::env::temp_dir()).is_some_and(|f| f > 0));
    }
}
