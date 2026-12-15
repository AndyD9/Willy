//! Instantanés de la machine : copies de son disque et de ses variables EFI par `clonefile`
//! (APFS) : instantanées, et sans place prise tant que le disque ne s'en écarte pas. Chacun vit
//! dans `machine/instantanes/<id>/`, avec `instantane.json`.
//!
//! Ce module ne touche qu'aux fichiers : la machine est arrêtée, ou mise en pause après avoir
//! vidé ses écritures, par l'appelant (`Machine::snapshot`).

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Fichiers de la machine copiés dans un instantané.
pub const FILES: [&str; 2] = ["disk.raw", "efi-vars"];
const META: &str = "instantane.json";
/// Instantanés automatiques gardés ; les plus anciens partent. Ceux pris à la main restent.
const KEEP_AUTO: usize = 7;
/// Âge du dernier instantané automatique au-delà duquel le démarrage en prend un.
const AUTO_EVERY_SECS: u64 = 24 * 3600;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub id: String,
    /// Secondes depuis 1970.
    pub created: u64,
    /// Pris de lui-même (au démarrage, une fois par jour), ou à la main.
    pub auto: bool,
}

pub fn dir(machine_dir: &Path) -> PathBuf {
    machine_dir.join("instantanes")
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Copie `src` en `dst` par `clonefile` : les blocs sont partagés jusqu'à ce que l'un change.
/// Hors APFS (ou ailleurs que sur macOS), une copie ordinaire.
pub fn clone(src: &Path, dst: &Path) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_encoded_bytes()).map_err(|e| anyhow!("{e}"));
        let (s, d) = (c(src)?, c(dst)?);
        if unsafe { libc::clonefile(s.as_ptr(), d.as_ptr(), 0) } == 0 {
            return Ok(());
        }
        let err = std::io::Error::last_os_error();
        // Volume sans clonage : on copie.
        if err.raw_os_error() != Some(libc::ENOTSUP) {
            return Err(anyhow!("copie de {} : {err}", src.display()));
        }
    }
    std::fs::copy(src, dst).with_context(|| format!("copie de {}", src.display()))?;
    Ok(())
}

/// Instantanés, du plus récent au plus ancien.
pub fn list(machine_dir: &Path) -> Vec<Snapshot> {
    let mut all: Vec<Snapshot> = std::fs::read_dir(dir(machine_dir))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| serde_json::from_slice(&std::fs::read(e.path().join(META)).ok()?).ok())
        .collect();
    all.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| b.id.cmp(&a.id)));
    all
}

/// Copie les fichiers de la machine dans un nouvel instantané. La machine doit être arrêtée ou
/// en pause, ses écritures vidées.
pub fn take(machine_dir: &Path, auto: bool) -> Result<Snapshot> {
    let created = now();
    let snap = Snapshot { id: format!("{created}-{}", &uuid::Uuid::new_v4().simple().to_string()[..6]), created, auto };
    let target = dir(machine_dir).join(&snap.id);
    std::fs::create_dir_all(&target)?;
    let copied = (|| {
        for name in FILES {
            let src = machine_dir.join(name);
            if src.exists() {
                clone(&src, &target.join(name))?;
            }
        }
        if !target.join(FILES[0]).exists() {
            bail!("la machine n'a pas de disque");
        }
        std::fs::write(target.join(META), serde_json::to_vec_pretty(&snap)?)?;
        Ok(())
    })();
    if let Err(e) = copied {
        std::fs::remove_dir_all(&target).ok();
        return Err(e);
    }
    if auto {
        prune(machine_dir);
    }
    Ok(snap)
}

/// Remet les fichiers de la machine dans l'état de l'instantané. La machine doit être arrêtée.
/// Chaque fichier est cloné à côté puis renommé : un échec en route laisse l'ancien en place.
pub fn restore(machine_dir: &Path, id: &str) -> Result<()> {
    let source = path_of(machine_dir, id)?;
    for name in FILES {
        let src = source.join(name);
        if !src.exists() {
            continue;
        }
        let tmp = machine_dir.join(format!("{name}.restauration"));
        std::fs::remove_file(&tmp).ok();
        clone(&src, &tmp)?;
        std::fs::rename(&tmp, machine_dir.join(name))?;
    }
    Ok(())
}

pub fn delete(machine_dir: &Path, id: &str) -> Result<()> {
    std::fs::remove_dir_all(path_of(machine_dir, id)?)?;
    Ok(())
}

/// Dossier d'un instantané existant ; l'id vient de l'interface : rien d'autre qu'un nom.
fn path_of(machine_dir: &Path, id: &str) -> Result<PathBuf> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        bail!("instantané inconnu : {id}");
    }
    let p = dir(machine_dir).join(id);
    if !p.join(META).exists() {
        bail!("instantané inconnu : {id}");
    }
    Ok(p)
}

/// Garde les `KEEP_AUTO` instantanés automatiques les plus récents.
fn prune(machine_dir: &Path) {
    for old in list(machine_dir).into_iter().filter(|s| s.auto).skip(KEEP_AUTO) {
        delete(machine_dir, &old.id).ok();
    }
}

/// Faut-il un instantané automatique (aucun depuis `AUTO_EVERY_SECS`) ?
pub fn auto_due(machine_dir: &Path) -> bool {
    list(machine_dir).iter().find(|s| s.auto).is_none_or(|s| now().saturating_sub(s.created) >= AUTO_EVERY_SECS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine() -> PathBuf {
        let d = std::env::temp_dir().join(format!("willyagent-instantanes-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("disk.raw"), "disque v1").unwrap();
        std::fs::write(d.join("efi-vars"), "efi v1").unwrap();
        d
    }

    #[test]
    fn a_snapshot_brings_the_disk_back() {
        let d = machine();
        assert!(auto_due(&d));
        let s = take(&d, true).unwrap();
        assert!(!auto_due(&d));
        std::fs::write(d.join("disk.raw"), "disque v2").unwrap();
        std::fs::write(d.join("efi-vars"), "efi v2").unwrap();
        assert_eq!(list(&d), vec![s.clone()]);
        restore(&d, &s.id).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("disk.raw")).unwrap(), "disque v1");
        assert_eq!(std::fs::read_to_string(d.join("efi-vars")).unwrap(), "efi v1");
        // L'instantané n'a pas bougé : on peut y revenir encore.
        std::fs::write(d.join("disk.raw"), "disque v3").unwrap();
        restore(&d, &s.id).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("disk.raw")).unwrap(), "disque v1");
        delete(&d, &s.id).unwrap();
        assert!(list(&d).is_empty());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn only_the_last_automatic_snapshots_are_kept() {
        let d = machine();
        let manual = take(&d, false).unwrap();
        for i in 0..KEEP_AUTO + 2 {
            // Des dates distinctes et croissantes, sans attendre.
            let s = take(&d, true).unwrap();
            let meta = dir(&d).join(&s.id).join(META);
            let mut s2 = s.clone();
            s2.created = 1_000 + i as u64;
            std::fs::write(meta, serde_json::to_vec(&s2).unwrap()).unwrap();
        }
        take(&d, true).unwrap();
        let all = list(&d);
        assert_eq!(all.iter().filter(|s| s.auto).count(), KEEP_AUTO);
        assert!(all.contains(&manual));
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn ids_from_outside_stay_in_the_folder() {
        let d = machine();
        for id in ["", "..", "../disk.raw", "a/b", "inconnu"] {
            assert!(restore(&d, id).is_err() && delete(&d, id).is_err(), "{id}");
        }
        std::fs::remove_dir_all(&d).ok();
    }
}
