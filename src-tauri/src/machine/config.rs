//! Réglages de la machine, gardés dans son propre dossier (`machine.json`) plutôt que dans les
//! réglages de l'app : le code commun avec Willy n'a pas à les connaître.

use crate::json_file::{self, Read};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub cpus: u32,
    /// Mémoire vive, en Go : elle est prise à côté du serveur de modèles.
    pub memory_gb: u32,
    /// Taille du disque, en Go. Le fichier est creux : seule la place écrite compte.
    pub disk_gb: u32,
    /// Adresse MAC, tirée une fois : la machine garde la même adresse sur le réseau.
    pub mac: String,
    /// Le premier démarrage est allé au bout : bureau installé.
    pub installed: bool,
    /// Internet branché : la carte réseau de la machine, et le proxy de l'app.
    pub internet: bool,
    /// Dossiers du Mac donnés à la machine (voir `folders.rs`).
    pub folders: Vec<super::folders::Folder>,
}

impl Default for Config {
    fn default() -> Self {
        Config { cpus: 4, memory_gb: 4, disk_gb: 20, mac: String::new(), installed: false, internet: true, folders: vec![] }
    }
}

impl Config {
    pub const CPUS: RangeInclusive<u32> = 1..=8;
    pub const MEMORY_GB: RangeInclusive<u32> = 2..=16;

    /// Les réglages enregistrés, ou ceux par défaut si le fichier manque. S'il est illisible, Internet
    /// est coupé : l'utilisateur l'avait peut-être coupé, et rien ne le dit plus.
    pub fn load(path: &Path) -> Config {
        match json_file::read::<Config>(path) {
            Read::Found(config) => config.clamped(),
            Read::Missing => Config::default().clamped(),
            Read::Broken => Config { internet: false, ..Config::default() }.clamped(),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        json_file::write(path, self)
    }

    /// Valeurs ramenées dans ce que la machine accepte.
    pub fn clamped(mut self) -> Config {
        self.cpus = self.cpus.clamp(*Self::CPUS.start(), *Self::CPUS.end());
        self.memory_gb = self.memory_gb.clamp(*Self::MEMORY_GB.start(), *Self::MEMORY_GB.end());
        self.disk_gb = self.disk_gb.max(super::image::MIN_DISK_GB);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_gives_defaults_a_broken_one_cuts_internet_and_values_are_clamped() {
        let dir = crate::testing::temp_dir();
        let path = dir.join("machine.json");
        assert_eq!(Config::load(&path), Config::default());
        std::fs::write(&path, "pas du json").unwrap();
        assert_eq!(Config::load(&path), Config { internet: false, ..Config::default() });
        let c = Config { cpus: 64, memory_gb: 1, disk_gb: 1, mac: "x".into(), installed: true, internet: false, folders: vec![] };
        c.save(&path).unwrap();
        let back = Config::load(&path);
        assert_eq!((back.cpus, back.memory_gb, back.disk_gb), (8, 2, super::super::image::MIN_DISK_GB));
        assert!(back.installed && !back.internet);
        // Un fichier d'avant l'interrupteur : Internet branché.
        std::fs::write(&path, r#"{"cpus": 2}"#).unwrap();
        assert!(Config::load(&path).internet);
        std::fs::remove_dir_all(&dir).ok();
    }
}
