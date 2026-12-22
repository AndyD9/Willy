//! Préparer la machine (image de Debian, disque, configuration du premier démarrage), et la supprimer.

use super::paths::free_space;
use super::{Config, Machine, Paths, exchange_dir, image, seed, supported};
use crate::state::AppState;
use anyhow::{Result, bail};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// Place à garder libre avant de préparer la machine : l'archive, le disque décompressé et le
/// bureau installé au premier démarrage.
const SPACE_NEEDED: u64 = 10 << 30;

/// Adresse MAC administrée localement, tirée au hasard.
fn random_mac() -> String {
    let b = uuid::Uuid::new_v4().into_bytes();
    let first = (b[0] & 0xfc) | 0x02;
    format!("{first:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}", b[1], b[2], b[3], b[4], b[5])
}

impl Machine {
    fn set_step(state: &AppState, step: &str, progress: Option<(u64, u64)>) {
        let changed = {
            let mut inner = state.machine.lock();
            let percent = |p: Option<(u64, u64)>| p.map(|(d, t)| d * 100 / t.max(1));
            let before = inner.preparing.as_ref().map(|(s, p)| (s.clone(), percent(*p)));
            inner.preparing = Some((step.to_string(), progress));
            before != Some((step.to_string(), percent(progress)))
        };
        if changed {
            state.signal("machine", "");
        }
    }

    /// Prépare la machine en tâche de fond : image téléchargée et vérifiée, disque, configuration
    /// du premier démarrage. L'interface suit par le signal « machine ».
    pub fn prepare(state: &Arc<AppState>) -> Result<()> {
        if !supported() {
            bail!("ce Mac ne peut pas faire tourner la machine (Apple Silicon et macOS 14 au moins)");
        }
        let cancel = CancellationToken::new();
        {
            let mut inner = state.machine.lock();
            if inner.preparing.is_some() {
                return Ok(());
            }
            inner.preparing = Some(("Vérification de la place libre".into(), None));
            inner.error = None;
            inner.cancel = Some(cancel.clone());
        }
        state.signal("machine", "");
        let state = state.clone();
        tokio::spawn(async move {
            let result = prepare_steps(&state, &cancel).await;
            {
                let mut inner = state.machine.lock();
                inner.preparing = None;
                inner.cancel = None;
                inner.error = result.err().map(|e| format!("{e:#}"));
            }
            state.signal("machine", "");
        });
        Ok(())
    }

    /// Arrête une préparation en cours.
    pub fn cancel_prepare(&self) {
        if let Some(c) = &self.lock().cancel {
            c.cancel();
        }
    }

    /// Supprime la machine (disque, réglages, état). Le dossier d'échange reste : ce sont tes
    /// fichiers.
    pub async fn delete(state: &Arc<AppState>) -> Result<()> {
        if state.machine.lock().preparing.is_some() {
            bail!("préparation en cours : l'arrêter d'abord");
        }
        Self::stop(state).await?;
        let dir = Paths::new(&state.data_dir).dir;
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        state.machine.lock().error = None;
        state.signal("machine", "");
        Ok(())
    }
}

async fn prepare_steps(state: &Arc<AppState>, cancel: &CancellationToken) -> Result<()> {
    let paths = Paths::new(&state.data_dir);
    std::fs::create_dir_all(paths.system())?;
    std::fs::create_dir_all(exchange_dir())?;
    let disk = paths.disk();
    if !disk.exists() {
        if let Some(free) = free_space(&paths.dir)
            && free < SPACE_NEEDED
        {
            bail!(
                "pas assez de place : il faut {} Go libres, il en reste {}",
                SPACE_NEEDED >> 30,
                free >> 30
            );
        }
        let archive = paths.archive();
        if !archive.exists() {
            Machine::set_step(state, "Téléchargement de Debian 13", Some((0, image::SIZE)));
            let s = state.clone();
            image::download(&state.http, &archive, cancel, move |done, total| {
                Machine::set_step(&s, "Téléchargement de Debian 13", Some((done, total)));
            })
            .await?;
        }
        Machine::set_step(state, "Préparation du disque", Some((0, 1)));
        let config = Config::load(&paths.config());
        let (s, c) = (state.clone(), cancel.clone());
        let (a, d) = (archive.clone(), disk.clone());
        tokio::task::spawn_blocking(move || {
            image::extract(&a, &d, config.disk_gb, &c, |done, total| {
                Machine::set_step(&s, "Préparation du disque", Some((done, total)));
            })
        })
        .await??;
        std::fs::remove_file(&archive).ok();
    }
    Machine::set_step(state, "Configuration du premier démarrage", None);
    let mut config = Config::load(&paths.config());
    if config.mac.is_empty() {
        config.mac = random_mac();
    }
    config.save(&paths.config())?;
    let dir = paths.dir.clone();
    tokio::task::spawn_blocking(move || seed::build_iso(&dir, &seed::Host::detect(), &format!("willyagent-{}", uuid::Uuid::new_v4())))
        .await??;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_address_is_locally_administered_unicast() {
        let mac = random_mac();
        assert_eq!(mac.len(), 17);
        let first = u8::from_str_radix(&mac[..2], 16).unwrap();
        assert_eq!(first & 0x03, 0x02);
        assert_ne!(random_mac(), mac);
    }
}
