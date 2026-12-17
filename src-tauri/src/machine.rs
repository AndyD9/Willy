//! La machine de l'Assistant : une VM Linux (Debian, bureau Xfce) que l'app crée, démarre et
//! arrête elle-même avec Virtualization.framework. Plan : `docs/PLAN-assistant.md`, étape 1.
//!
//! Tout vit dans `<données de l'app>/machine/` : le disque (`disk.raw`, fichier creux), les
//! variables EFI, l'identifiant de la machine, la configuration du premier démarrage, la console
//! et `machine.json`. Dossiers partagés avec elle : `system/`, où elle écrit ses fichiers d'état,
//! `memoire/` (sa mémoire), le dossier d'échange `~/Willy/Échange`, et les dossiers du Mac
//! que tu lui donnes, sur demande (`folders.rs`).
//! L'app parle à la machine allumée par `willy-guest` (`guest.rs`), sur vsock.
//!
//! Elle ne tourne que sur macOS (Virtualization.framework). Ailleurs (Windows, Linux), le module
//! n'est compilé que pour ses bouchons, qui disent « macOS seulement » : ce qui ne sert qu'à la
//! vraie machine y est inutilisé, sans que ce soit une erreur.
#![cfg_attr(not(target_os = "macos"), allow(dead_code, unused_imports))]

mod config;
pub mod folders;
pub mod guest;
mod image;
pub mod network;
#[cfg(target_os = "macos")]
pub mod screen;
mod seed;
pub mod snapshots;
pub mod tools;
#[cfg(target_os = "macos")]
mod vz;

pub use config::Config;

use crate::state::AppState;
use anyhow::{Result, anyhow, bail};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// Étiquettes des dossiers partagés, telles que la machine les monte. Les noms internes à la
/// machine (cette étiquette, `/opt/willyagent`, les services `willyagent-*`) viennent de sa
/// première version : gardés, pour qu'une machine déjà installée démarre toujours.
pub const TAG_SYSTEM: &str = "willyagent";
pub const TAG_EXCHANGE: &str = "echange";
/// La mémoire de l'agent : `~/memoire` dans la machine, `machine/memoire` sur le Mac, où l'app la
/// lit pour la donner au modèle sans démarrer la machine.
pub const TAG_MEMORY: &str = "memoire";
/// Fichiers d'état écrits par la machine dans `system/` : démarrage vu (à chaque démarrage,
/// tôt), installation finie (une fois), bureau prêt (à chaque démarrage, avec l'id du démarrage).
pub const STATE_SEEN: &str = "vue";
pub const STATE_INSTALLED: &str = "installee";
pub const STATE_BOOTED: &str = "demarree";
/// Script de démarrage que l'app dépose dans `system/` (voir `seed::boot_script`).
pub const BOOT_SCRIPT: &str = "demarrage.sh";

/// Place à garder libre avant de préparer la machine : l'archive, le disque décompressé et le
/// bureau installé au premier démarrage.
const SPACE_NEEDED: u64 = 10 << 30;
/// Temps laissé au système invité pour s'éteindre proprement avant l'arrêt forcé.
const STOP_GRACE: Duration = Duration::from_secs(30);
/// À la fermeture de l'app, moins longtemps : l'utilisateur attend.
const EXIT_GRACE: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_secs(1);
/// Attente du bureau quand un outil de l'Assistant allume la machine : plus long au premier
/// démarrage, qui installe le bureau.
const BOOT_WAIT: Duration = Duration::from_secs(180);
/// Essais, tous les quarts de seconde, avant qu'un dossier du Mac donné soit vu par la machine.
const FOLDER_SETTLE_TRIES: u32 = 20;
const INSTALL_WAIT: Duration = Duration::from_secs(30 * 60);
/// Taille de l'écran de la machine.
const SCREEN: (u32, u32) = (1440, 900);

/// Ce que l'interface affiche de la machine.
#[derive(Serialize, Clone, Debug)]
pub struct Status {
    /// absent | preparing | stopped | starting | running | paused | stopping | error
    pub state: &'static str,
    /// Étape en cours de la préparation ou du premier démarrage.
    pub step: Option<String>,
    /// Avancement (fait, total) de l'étape.
    pub progress: Option<(u64, u64)>,
    /// Premier démarrage fini : le bureau est installé.
    pub installed: bool,
    /// Le bureau a démarré depuis le dernier démarrage de la machine.
    pub ready: bool,
    pub error: Option<String>,
    /// Place prise par le disque de la machine (octets réellement écrits).
    pub disk_used: u64,
    pub config: Config,
    pub exchange: String,
    /// Virtualisation possible sur ce Mac.
    pub supported: bool,
    /// L'utilisateur a la main sur la machine : l'agent attend qu'il la rende.
    pub control: bool,
    pub snapshots: Vec<snapshots::Snapshot>,
}

#[derive(Default)]
struct Inner {
    /// Préparation en cours : étape et avancement.
    preparing: Option<(String, Option<(u64, u64)>)>,
    /// Arrêt demandé par l'app : la machine qui s'arrête n'est pas une erreur.
    stopping: bool,
    error: Option<String>,
    cancel: Option<CancellationToken>,
    /// Instantané en cours : la machine est en pause pour lui, sans que l'utilisateur l'ait voulu.
    snapshotting: bool,
    /// Ce que l'utilisateur a dit en rendant la main, pour la prochaine action de l'agent.
    handback: Option<String>,
    /// Dernière conversation de l'Assistant à avoir agi dans la machine : le journal du réseau
    /// lui attribue ce que la machine demande ensuite.
    last_session: Option<String>,
    #[cfg(target_os = "macos")]
    vm: Option<Arc<vz::Vm>>,
}

pub struct Machine {
    inner: Mutex<Inner>,
    /// L'utilisateur a la main ; l'agent attend que ça repasse à false.
    control: tokio::sync::watch::Sender<bool>,
    /// Internet vient d'être coupé : les connexions ouvertes se ferment (`network.rs`).
    internet_cut: tokio::sync::Notify,
    /// Un démarrage à la fois : deux machines ne doivent pas ouvrir le même disque.
    starting: tokio::sync::Mutex<()>,
}

impl Default for Machine {
    fn default() -> Self {
        Machine {
            inner: Mutex::default(),
            control: tokio::sync::watch::channel(false).0,
            internet_cut: tokio::sync::Notify::new(),
            starting: tokio::sync::Mutex::default(),
        }
    }
}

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
    fn archive(&self) -> PathBuf {
        self.dir.join("image.tar.xz")
    }
    fn disk(&self) -> PathBuf {
        self.dir.join("disk.raw")
    }
    fn system(&self) -> PathBuf {
        self.dir.join("system")
    }
    pub fn memory(&self) -> PathBuf {
        self.dir.join("memoire")
    }
    fn state_file(&self, name: &str) -> PathBuf {
        self.system().join(name)
    }
}

/// Les dossiers donnés, au format du partage : nom, dossier, lecture seule.
fn folder_shares(list: &[folders::Folder]) -> Vec<(String, PathBuf, bool)> {
    list.iter().map(|f| (f.name.clone(), PathBuf::from(&f.path), !f.write)).collect()
}

/// Le dossier d'échange, partagé avec la machine : `~/Willy/Échange` (nom de l'app, `app_id.rs`).
pub fn exchange_dir() -> PathBuf {
    crate::tools::home_dir().unwrap_or_default().join(crate::app_id::NAME).join("Échange")
}

/// Place libre sur le volume qui contient `path`.
#[cfg(unix)]
fn free_space(path: &Path) -> Option<u64> {
    let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0).then(|| s.f_bavail as u64 * s.f_frsize as u64)
}

#[cfg(not(unix))]
fn free_space(_: &Path) -> Option<u64> {
    None
}

/// Octets réellement écrits d'un fichier creux (sa taille, hors Unix).
fn allocated(path: &Path) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(path).map(|m| m.blocks() * 512).unwrap_or(0)
    }
    #[cfg(not(unix))]
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

/// Adresse MAC administrée localement, tirée au hasard.
fn random_mac() -> String {
    let b = uuid::Uuid::new_v4().into_bytes();
    let first = (b[0] & 0xfc) | 0x02;
    format!("{first:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}", b[1], b[2], b[3], b[4], b[5])
}

impl Machine {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap()
    }

    pub fn status(&self, data_dir: &Path) -> Status {
        let paths = Paths::new(data_dir);
        let config = Config::load(&paths.config());
        let inner = self.lock();
        let disk = paths.disk();
        #[cfg(target_os = "macos")]
        let vm_state = inner.vm.as_ref().map(|vm| vm.state());
        #[cfg(not(target_os = "macos"))]
        let vm_state: Option<()> = None;
        let state = match (&inner.preparing, vm_state) {
            (Some(_), _) => "preparing",
            #[cfg(target_os = "macos")]
            (None, Some(s)) => match s {
                vz::State::Running => "running",
                vz::State::Starting | vz::State::Resuming => "starting",
                vz::State::Paused | vz::State::Pausing => "paused",
                vz::State::Stopping => "stopping",
                vz::State::Stopped => "stopped",
                vz::State::Error => "error",
            },
            _ if disk.exists() => "stopped",
            _ => "absent",
        };
        let installed = config.installed || paths.state_file(STATE_INSTALLED).exists();
        let ready = state == "running" && paths.state_file(STATE_BOOTED).exists();
        let step = match (&inner.preparing, state) {
            (Some((step, _)), _) => Some(step.clone()),
            (None, "running" | "starting") if !installed => Some(if paths.state_file(STATE_SEEN).exists() {
                "Premier démarrage : installation du bureau (plusieurs minutes)".into()
            } else {
                "Premier démarrage".into()
            }),
            (None, "running") if !ready => Some("Démarrage du bureau".into()),
            _ => None,
        };
        Status {
            state,
            step,
            progress: inner.preparing.as_ref().and_then(|(_, p)| *p),
            installed,
            ready,
            error: inner.error.clone(),
            disk_used: allocated(&disk),
            config,
            exchange: exchange_dir().to_string_lossy().into_owned(),
            supported: supported(),
            control: *self.control.borrow(),
            snapshots: snapshots::list(&paths.dir),
        }
    }

    /// Une conversation de l'Assistant agit dans la machine.
    pub fn note_session(&self, session_id: &str) {
        self.lock().last_session = Some(session_id.to_string());
    }

    pub fn last_session(&self) -> Option<String> {
        self.lock().last_session.clone()
    }

    /// Branche ou coupe Internet dans la machine : gardé pour les démarrages suivants, et
    /// appliqué tout de suite à la machine allumée (sa carte réseau, et le proxy de l'app).
    pub fn set_internet(&self, data_dir: &Path, on: bool) -> Result<()> {
        let paths = Paths::new(data_dir);
        std::fs::create_dir_all(&paths.dir)?;
        let config = Config { internet: on, ..Config::load(&paths.config()) };
        config.save(&paths.config())?;
        if !on {
            self.internet_cut.notify_waiters();
        }
        #[cfg(target_os = "macos")]
        if let Some(vm) = self.vm() {
            vm.set_network(on);
        }
        Ok(())
    }

    /// Donne un dossier du Mac à la machine, ou change ses droits : gardé pour les démarrages
    /// suivants, et appliqué tout de suite à la machine allumée. Le texte dit où le trouver.
    pub fn share_folder(&self, data_dir: &Path, path: &str, write: bool) -> Result<(folders::Folder, String)> {
        let home = crate::tools::home_dir().unwrap_or_default();
        let real = folders::resolve(path, &home)?;
        folders::check(&real, &home, data_dir)?;
        let paths = Paths::new(data_dir);
        std::fs::create_dir_all(&paths.dir)?;
        let mut config = Config::load(&paths.config());
        let folder = folders::put(&mut config.folders, &real, write);
        config.save(&paths.config())?;
        Ok((folder, self.apply_folders(&config)))
    }

    /// Retire un dossier du Mac de la machine.
    pub fn unshare_folder(&self, data_dir: &Path, name: &str) -> Result<()> {
        let paths = Paths::new(data_dir);
        let mut config = Config::load(&paths.config());
        config.folders.retain(|f| f.name != name);
        config.save(&paths.config())?;
        self.apply_folders(&config);
        Ok(())
    }

    /// Applique la liste à la machine allumée ; dit quand elle sera visible.
    fn apply_folders(&self, config: &Config) -> String {
        #[cfg(target_os = "macos")]
        if let Some(vm) = self.vm() {
            return if vm.set_folders(folder_shares(&config.folders)) {
                "visible tout de suite".into()
            } else {
                "visible au prochain démarrage de la machine".into()
            };
        }
        let _ = config;
        "visible dès que la machine démarre".into()
    }

    /// La main revient à l'agent sans message (la machine s'est arrêtée).
    fn release(&self) {
        self.control.send_replace(false);
    }

    /// L'utilisateur prend la main : l'agent attendra avant sa prochaine action.
    pub fn take_control(&self) {
        self.control.send_replace(true);
        self.lock().handback = None;
    }

    /// L'utilisateur rend la main, avec ce qu'il a fait (peut être vide). Sans effet s'il ne
    /// l'avait pas.
    pub fn give_back(&self, note: &str) {
        if self.control.send_replace(false) {
            self.lock().handback = Some(note.trim().to_string());
        }
    }

    /// Pour une action de l'agent : attend que l'utilisateur ait rendu la main (`notice` le dit
    /// dans le fil), puis rend ce que l'utilisateur a dit en la rendant, une seule fois.
    pub async fn await_control(&self, notice: impl Fn(&str)) -> Option<String> {
        let mut rx = self.control.subscribe();
        if *rx.borrow_and_update() {
            notice("Tu as la main sur la machine : Willy attend que tu la rendes.");
            while rx.changed().await.is_ok() && *rx.borrow_and_update() {}
        }
        self.lock().handback.take()
    }

    /// Change le nombre de cœurs et la mémoire. Pris en compte au prochain démarrage.
    pub fn set_resources(&self, data_dir: &Path, cpus: u32, memory_gb: u32) -> Result<Config> {
        let paths = Paths::new(data_dir);
        std::fs::create_dir_all(&paths.dir)?;
        let config = Config { cpus, memory_gb, ..Config::load(&paths.config()) }.clamped();
        config.save(&paths.config())?;
        Ok(config)
    }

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

#[cfg(target_os = "macos")]
fn supported() -> bool {
    vz::supported()
}

#[cfg(not(target_os = "macos"))]
fn supported() -> bool {
    false
}

#[cfg(target_os = "macos")]
impl Machine {
    fn vm(&self) -> Option<Arc<vz::Vm>> {
        self.lock().vm.clone()
    }

    /// `willy-guest` prêt à répondre, pour un outil de l'Assistant : la machine est allumée ou
    /// sortie de pause s'il le faut, puis on attend son bureau. `notice` dit à l'utilisateur ce
    /// qu'on attend.
    pub async fn ready_guest(state: &Arc<AppState>, notice: impl Fn(&str)) -> Result<guest::Guest> {
        // Un instantané met la machine en pause un instant : ce n'est pas à l'agent de la reprendre.
        while state.machine.lock().snapshotting {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        let status = state.machine.status(&state.data_dir);
        match status.state {
            "absent" => bail!(
                "ta machine n'est pas encore préparée : l'utilisateur doit la préparer dans Réglages → Machine (une fois, quelques minutes)"
            ),
            "preparing" => bail!("ta machine est en cours de préparation (Réglages → Machine) : réessaie quand elle sera prête"),
            "running" if status.ready => {}
            "paused" => {
                notice("Reprise de la machine…");
                Self::resume(state).await?;
            }
            "running" | "starting" => notice("Démarrage de la machine…"),
            _ => {
                notice(if status.installed { "Démarrage de la machine…" } else { "Premier démarrage de la machine : installation du bureau, plusieurs minutes…" });
                Self::start(state).await?;
            }
        }
        let wait = if status.installed { BOOT_WAIT } else { INSTALL_WAIT };
        let until = tokio::time::Instant::now() + wait;
        loop {
            let s = state.machine.status(&state.data_dir);
            if let Some(e) = s.error {
                bail!("la machine n'a pas démarré : {e}");
            }
            if s.ready {
                break;
            }
            if tokio::time::Instant::now() > until {
                bail!("la machine n'a pas fini de démarrer à temps ({} s)", wait.as_secs());
            }
            tokio::time::sleep(POLL).await;
        }
        // Le service démarre avec le bureau, parfois juste après.
        let g = state.machine.guest()?;
        for _ in 0..20 {
            if g.hello().await.is_ok() {
                return Ok(g);
            }
            tokio::time::sleep(POLL).await;
        }
        g.hello().await.map_err(|e| anyhow!("willy-guest ne répond pas dans la machine : {e:#}"))?;
        Ok(g)
    }

    /// Attend que la machine allumée voie le dossier `name` sous `~/Mac` : juste après un
    /// changement, elle répond « Opération non permise » ou « introuvable » un court instant.
    pub async fn folder_settled(&self, name: &str) {
        let Ok(g) = self.guest() else { return };
        let cmd = format!("ls -A ~/Mac/{} >/dev/null 2>&1", tools::quoted(name));
        for _ in 0..FOLDER_SETTLE_TRIES {
            if g.exec(&cmd, None, Some(Duration::from_secs(5)), |_| {}).await.is_ok_and(|r| r.exit == Some(0)) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// `willy-guest` de la machine allumée.
    pub fn guest(&self) -> Result<guest::Guest> {
        match self.vm() {
            Some(vm) if vm.state() == vz::State::Running => Ok(guest::Guest::new(vm)),
            Some(_) => bail!("la machine n'est pas allumée (en pause ou en train de s'arrêter)"),
            None => bail!("la machine est éteinte"),
        }
    }

    /// Démarre la machine (préparée). Une tâche suit ensuite son état jusqu'à son arrêt.
    pub async fn start(state: &Arc<AppState>) -> Result<()> {
        let _one = state.machine.starting.lock().await;
        let paths = Paths::new(&state.data_dir);
        if let Some(vm) = state.machine.vm() {
            match vm.state() {
                vz::State::Paused => return Self::resume(state).await,
                vz::State::Stopped | vz::State::Error => {}
                _ => return Ok(()),
            }
        }
        if state.machine.lock().preparing.is_some() {
            bail!("la machine est en cours de préparation");
        }
        if !paths.disk().exists() {
            bail!("la machine n'est pas encore préparée");
        }
        let mut config = Config::load(&paths.config());
        // L'installation a pu finir pendant que l'app était fermée.
        if !config.installed && paths.state_file(STATE_INSTALLED).exists() {
            config.installed = true;
            config.save(&paths.config())?;
        }
        // Un instantané par jour, pris machine éteinte : le disque y est dans un état propre.
        if config.installed && snapshots::auto_due(&paths.dir) {
            let dir = paths.dir.clone();
            match tokio::task::spawn_blocking(move || snapshots::take(&dir, true)).await? {
                Ok(_) => state.signal("machine", ""),
                Err(e) => eprintln!("instantané automatique impossible : {e:#}"),
            }
        }
        std::fs::create_dir_all(paths.system())?;
        std::fs::create_dir_all(paths.memory())?;
        std::fs::create_dir_all(exchange_dir())?;
        for name in [STATE_SEEN, STATE_BOOTED] {
            std::fs::remove_file(paths.state_file(name)).ok();
        }
        std::fs::write(paths.state_file(BOOT_SCRIPT), seed::boot_script(&seed::Host::detect()))?;
        std::fs::write(paths.state_file(guest::SCRIPT_NAME), guest::SCRIPT)?;
        let seed = paths.dir.join("seed.iso");
        let spec = vz::Spec {
            cpus: config.cpus,
            memory_gb: config.memory_gb,
            disk: paths.disk(),
            // Une fois installée, la machine n'en a plus besoin : cloud-init ne rejoue pas.
            seed: (!config.installed && seed.exists()).then_some(seed),
            efi_vars: paths.dir.join("efi-vars"),
            machine_id: paths.dir.join("machine-id"),
            mac: config.mac.clone(),
            console: paths.dir.join("console.log"),
            shares: vec![(TAG_SYSTEM, paths.system(), false), (TAG_EXCHANGE, exchange_dir(), false), (TAG_MEMORY, paths.memory(), false)],
            screen: SCREEN,
            network: config.internet,
            folders: folder_shares(&config.folders),
        };
        let vm = Arc::new(vz::Vm::create(&spec)?);
        // Le proxy de la machine : willy-guest y passe ses connexions dès qu'il démarre.
        tokio::spawn(network::serve(state.clone(), vm.listen(network::PORT)?));
        {
            let mut inner = state.machine.lock();
            inner.vm = Some(vm.clone());
            inner.error = None;
            inner.stopping = false;
        }
        state.signal("machine", "");
        if let Err(e) = vm.start().await {
            state.machine.lock().vm = None;
            state.signal("machine", "");
            return Err(e.context("démarrage de la machine"));
        }
        tokio::spawn(watch(state.clone(), vm));
        Ok(())
    }

    /// Éteint la machine proprement, puis de force si elle ne s'est pas éteinte à temps.
    pub async fn stop(state: &Arc<AppState>) -> Result<()> {
        let Some(vm) = state.machine.vm() else { return Ok(()) };
        state.machine.lock().stopping = true;
        state.signal("machine", "");
        if vm.state() == vz::State::Paused {
            vm.resume().await.ok();
        }
        if vm.request_stop().is_ok() && wait_stopped(&vm, STOP_GRACE).await {
            return Ok(());
        }
        if !matches!(vm.state(), vz::State::Stopped | vz::State::Error) {
            vm.force_stop().await?;
        }
        Ok(())
    }

    /// La machine allumée, pour l'écran : sinon une erreur qui dit quoi faire.
    fn running_vm(&self) -> Result<Arc<vz::Vm>> {
        match self.vm() {
            Some(vm) if vm.state() == vz::State::Running => Ok(vm),
            _ => bail!("la machine n'est pas allumée"),
        }
    }

    /// Ouvre la fenêtre de l'écran en direct.
    pub fn show_screen(&self) -> Result<()> {
        screen::show(self.running_vm()?, *self.control.borrow());
        Ok(())
    }

    /// L'utilisateur prend la main, dans la fenêtre de l'écran.
    pub fn take_control_on_screen(&self) -> Result<()> {
        let vm = self.running_vm()?;
        self.take_control();
        screen::show(vm, true);
        Ok(())
    }

    /// L'utilisateur rend la main ; la fenêtre repasse en « regarder ».
    pub fn give_back_on_screen(&self, note: &str) {
        self.give_back(note);
        screen::set_control(false);
    }

    /// Mémoire et disque de la machine allumée.
    pub async fn stats(&self) -> Result<guest::Stats> {
        self.guest()?.stats(false).await
    }

    /// Prend un instantané. Machine allumée : ses écritures sont vidées, elle est mise en pause le
    /// temps de la copie (instantanée), puis reprend.
    pub async fn snapshot(state: &Arc<AppState>) -> Result<snapshots::Snapshot> {
        let status = state.machine.status(&state.data_dir);
        match status.state {
            "absent" | "preparing" => bail!("la machine n'est pas encore préparée"),
            "starting" | "stopping" => bail!("la machine démarre ou s'arrête : réessaie dans un instant"),
            _ if !status.installed => bail!("attends la fin du premier démarrage de la machine"),
            _ => {}
        }
        let vm = state.machine.vm().filter(|vm| vm.state() == vz::State::Running);
        {
            let mut inner = state.machine.lock();
            if inner.snapshotting {
                bail!("un instantané est déjà en cours");
            }
            inner.snapshotting = true;
        }
        let result = async {
            if let Some(vm) = &vm {
                if let Ok(g) = state.machine.guest() {
                    g.stats(true).await.ok();
                }
                vm.pause().await?;
            }
            let dir = Paths::new(&state.data_dir).dir;
            let taken = tokio::task::spawn_blocking(move || {
                // Ce que macOS garde encore en mémoire pour le disque part d'abord sur le disque.
                std::fs::File::open(dir.join(snapshots::FILES[0]))?.sync_all()?;
                snapshots::take(&dir, false)
            })
            .await
            .map_err(|e| anyhow!("{e}"))
            .and_then(|r| r);
            if let Some(vm) = &vm {
                vm.resume().await?;
            }
            taken
        }
        .await;
        state.machine.lock().snapshotting = false;
        state.signal("machine", "");
        result
    }

    /// Ramène la machine à un instantané : elle est éteinte d'abord.
    pub async fn restore(state: &Arc<AppState>, id: &str) -> Result<()> {
        if state.machine.lock().preparing.is_some() {
            bail!("préparation en cours");
        }
        Self::stop(state).await?;
        let (dir, id) = (Paths::new(&state.data_dir).dir, id.to_string());
        tokio::task::spawn_blocking(move || snapshots::restore(&dir, &id)).await??;
        state.signal("machine", "");
        Ok(())
    }

    pub async fn pause(state: &Arc<AppState>) -> Result<()> {
        let vm = state.machine.vm().ok_or_else(|| anyhow!("la machine est arrêtée"))?;
        vm.pause().await?;
        state.signal("machine", "");
        Ok(())
    }

    pub async fn resume(state: &Arc<AppState>) -> Result<()> {
        let vm = state.machine.vm().ok_or_else(|| anyhow!("la machine est arrêtée"))?;
        vm.resume().await?;
        state.signal("machine", "");
        Ok(())
    }

    /// À la fermeture de l'app : la machine s'éteint proprement si elle le peut dans le temps
    /// laissé, sinon elle est arrêtée de force. Bloquant.
    pub fn shutdown(&self) {
        let Some(vm) = self.vm() else { return };
        self.lock().stopping = true;
        if vm.state() == vz::State::Paused {
            return;
        }
        let _ = vm.request_stop();
        let until = std::time::Instant::now() + EXIT_GRACE;
        while std::time::Instant::now() < until {
            if matches!(vm.state(), vz::State::Stopped | vz::State::Error) {
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

#[cfg(target_os = "macos")]
async fn wait_stopped(vm: &vz::Vm, grace: Duration) -> bool {
    let until = tokio::time::Instant::now() + grace;
    while tokio::time::Instant::now() < until {
        if matches!(vm.state(), vz::State::Stopped | vz::State::Error) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    false
}

/// Suit la machine démarrée : prévient l'interface quand son état change, note la fin de
/// l'installation, et l'oublie une fois arrêtée.
#[cfg(target_os = "macos")]
async fn watch(state: Arc<AppState>, vm: Arc<vz::Vm>) {
    let paths = Paths::new(&state.data_dir);
    let mut last = None;
    loop {
        tokio::time::sleep(POLL).await;
        let s = vm.state();
        let files = [STATE_SEEN, STATE_INSTALLED, STATE_BOOTED].map(|f| paths.state_file(f).exists());
        if files[1] {
            let mut config = Config::load(&paths.config());
            if !config.installed {
                config.installed = true;
                config.save(&paths.config()).ok();
            }
        }
        if last != Some((s, files)) {
            last = Some((s, files));
            state.signal("machine", "");
        }
        if matches!(s, vz::State::Stopped | vz::State::Error) {
            let mut inner = state.machine.lock();
            let current = inner.vm.as_ref().is_some_and(|v| Arc::ptr_eq(v, &vm));
            if current {
                if s == vz::State::Error && !inner.stopping {
                    inner.error = Some("la machine s'est arrêtée sur une erreur (voir console.log)".into());
                }
                inner.vm = None;
                inner.stopping = false;
            }
            drop(inner);
            if current {
                state.machine.release();
                screen::close();
            }
            state.signal("machine", "");
            return;
        }
    }
}

#[cfg(not(target_os = "macos"))]
const MAC_ONLY: &str = "la machine de l'Assistant ne tourne que sur macOS";

#[cfg(not(target_os = "macos"))]
impl Machine {
    pub async fn start(_: &Arc<AppState>) -> Result<()> {
        bail!(MAC_ONLY)
    }
    pub async fn stop(_: &Arc<AppState>) -> Result<()> {
        Ok(())
    }
    pub async fn pause(_: &Arc<AppState>) -> Result<()> {
        Ok(())
    }
    pub async fn resume(_: &Arc<AppState>) -> Result<()> {
        Ok(())
    }
    pub fn shutdown(&self) {}
    pub fn show_screen(&self) -> Result<()> {
        bail!(MAC_ONLY)
    }
    pub fn take_control_on_screen(&self) -> Result<()> {
        self.show_screen()
    }
    pub fn give_back_on_screen(&self, note: &str) {
        self.give_back(note);
    }
    pub async fn stats(&self) -> Result<guest::Stats> {
        bail!(MAC_ONLY)
    }
    pub async fn snapshot(_: &Arc<AppState>) -> Result<snapshots::Snapshot> {
        bail!(MAC_ONLY)
    }
    pub async fn restore(_: &Arc<AppState>, _: &str) -> Result<()> {
        bail!(MAC_ONLY)
    }
}

/// Pour un essai sur la vraie machine : l'état de l'app sur ses vraies données (là où est sa
/// machine, ou `WILLY_MACHINE_DATA_DIR`), avec une base neuve hors de ces données, effacée à la fin.
#[cfg(test)]
pub struct RealMachine {
    pub state: Arc<AppState>,
    pub data: PathBuf,
    db: PathBuf,
}

#[cfg(test)]
impl RealMachine {
    pub fn open() -> RealMachine {
        let data = std::env::var_os("WILLY_MACHINE_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| crate::tools::home_dir().unwrap().join("Library/Application Support").join(crate::app_id::ID));
        std::fs::create_dir_all(&data).unwrap();
        let db = std::env::temp_dir().join(format!("willy-essai-{}.db", uuid::Uuid::new_v4()));
        let store = crate::store::Store::open(&db).unwrap();
        RealMachine { state: Arc::new(AppState::new(store, data.clone())), data, db }
    }
}

#[cfg(test)]
impl Drop for RealMachine {
    fn drop(&mut self) {
        for ext in ["", "-wal", "-shm"] {
            std::fs::remove_file(format!("{}{ext}", self.db.display())).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L'agent attend que l'utilisateur rende la main, et apprend une seule fois ce qu'il a dit.
    #[tokio::test]
    async fn the_agent_waits_while_the_user_has_control() {
        let m = Machine::default();
        assert_eq!(m.await_control(|_: &str| panic!("personne n'a la main")).await, None);
        m.take_control();
        let told = std::sync::Mutex::new(Vec::new());
        let waiting = m.await_control(|n: &str| told.lock().unwrap().push(n.to_string()));
        tokio::pin!(waiting);
        assert!(tokio::time::timeout(Duration::from_millis(50), &mut waiting).await.is_err(), "l'agent n'a pas attendu");
        assert_eq!(told.lock().unwrap().len(), 1);
        m.give_back(" j'ai accepté les cookies ");
        assert_eq!(waiting.await, Some("j'ai accepté les cookies".into()));
        assert_eq!(m.await_control(|_: &str| {}).await, None);
        // Rendre la main qu'on n'avait pas ne dit rien à l'agent.
        m.give_back("rien");
        assert_eq!(m.await_control(|_: &str| {}).await, None);
    }

    #[test]
    fn mac_address_is_locally_administered_unicast() {
        let mac = random_mac();
        assert_eq!(mac.len(), 17);
        let first = u8::from_str_radix(&mac[..2], 16).unwrap();
        assert_eq!(first & 0x03, 0x02);
        assert_ne!(random_mac(), mac);
    }

    #[test]
    fn status_of_a_new_machine_is_absent() {
        let dir = std::env::temp_dir().join(format!("willy-machine-{}", uuid::Uuid::new_v4()));
        let m = Machine::default();
        let s = m.status(&dir);
        assert_eq!((s.state, s.installed, s.ready, s.disk_used), ("absent", false, false, 0));
        assert_eq!(s.config, Config::default());
        std::fs::create_dir_all(Paths::new(&dir).dir).unwrap();
        std::fs::write(Paths::new(&dir).disk(), b"").unwrap();
        assert_eq!(m.status(&dir).state, "stopped");
        let c = m.set_resources(&dir, 2, 6).unwrap();
        assert_eq!((c.cpus, c.memory_gb), (2, 6));
        assert_eq!(m.status(&dir).config.memory_gb, 6);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn free_space_is_read() {
        assert!(free_space(&std::env::temp_dir()).is_some_and(|f| f > 0));
    }

    /// La vraie machine, de bout en bout : préparation (téléchargement de l'image, environ
    /// 300 Mo), premier démarrage jusqu'au bureau (installation, environ 1,5 Go depuis les
    /// dépôts Debian), arrêt propre. Elle est préparée dans les données de l'app, qui la
    /// retrouve ensuite telle quelle (`WILLY_MACHINE_DATA_DIR` pour un autre dossier).
    ///
    /// Ce que `willy-guest` sait faire, dans la machine allumée. Les captures vont dans le dossier
    /// temporaire, pour les regarder.
    #[cfg(target_os = "macos")]
    async fn check_guest(g: &guest::Guest) {
        use guest::{Gesture, Target};
        let mut version = g.hello().await;
        for _ in 0..30 {
            if version.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
            version = g.hello().await;
        }
        eprintln!("willy-guest {}", version.unwrap());
        let stats = g.stats(true).await.unwrap();
        assert!(stats.mem_used > 0 && stats.mem_used < stats.mem_total && stats.disk_used < stats.disk_total, "{stats:?}");
        // Une commande à lancer dans la machine pour l'examiner : `WILLY_MACHINE_PROBE='locale'`.
        if let Ok(probe) = std::env::var("WILLY_MACHINE_PROBE") {
            let r = g.exec(&probe, None, None, |_| {}).await.unwrap();
            eprintln!("--- sonde\n{}---", r.output);
        }

        // Commandes : sortie au fil de l'eau, code de sortie, sous willy ; délai dépassé.
        let mut streamed = Vec::new();
        let r = g.exec("echo un; sleep 1; echo deux; whoami; exit 3", None, None, |s| streamed.push(s.to_string())).await.unwrap();
        assert_eq!((r.exit, r.output.as_str()), (Some(3), "un\ndeux\nwilly\n"));
        assert!(streamed.len() >= 2, "sortie en un seul morceau : {streamed:?}");
        let r = g.exec("sleep 30", None, Some(Duration::from_secs(1)), |_| {}).await.unwrap();
        assert!(r.timed_out && r.exit.is_none(), "{r:?}");

        // Fichiers, et le dossier d'échange vu depuis la machine.
        g.write("essai-willy/bonjour.txt", "Bonjour, é\n".as_bytes()).await.unwrap();
        assert_eq!(g.read("essai-willy/bonjour.txt").await.unwrap(), "Bonjour, é\n".as_bytes());
        let list = g.list("essai-willy").await.unwrap();
        assert_eq!(list.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["bonjour.txt"]);
        assert!(g.read("essai-willy/absent").await.is_err());
        let r = g.exec("test -d ~/Échange && rm -r essai-willy", None, None, |_| {}).await.unwrap();
        assert_eq!(r.exit, Some(0), "{}", r.output);

        // Écran, accessibilité et clavier : un terminal ouvert, on y tape une commande.
        g.exec("xfce4-terminal --title=essai-willy >/dev/null 2>&1 &", None, None, |_| {}).await.unwrap();
        tokio::time::sleep(Duration::from_secs(3)).await;
        let look = g.look().await.unwrap();
        eprintln!("--- look ({} éléments)\n{}\n---", look.elements, look.text.lines().take(40).collect::<Vec<_>>().join("\n"));
        assert!(look.text.contains("essai-willy"), "le terminal n'apparaît pas dans l'arbre");
        g.input(&Gesture::Type { text: "echo écrit-par-willy > /tmp/essai-willy".into() }).await.unwrap();
        g.input(&Gesture::Key { keys: "Return".into() }).await.unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        let r = g.exec("cat /tmp/essai-willy", None, None, |_| {}).await.unwrap();
        assert_eq!(r.output, "écrit-par-willy\n", "la frappe n'est pas arrivée dans le terminal");
        let shot = g.screenshot(Some(720)).await.unwrap();
        assert_eq!((&shot.png[1..4], shot.width, shot.height), (&b"PNG"[..], 720, 450));
        let file = std::env::temp_dir().join("willy-ecran.png");
        std::fs::write(&file, &shot.png).unwrap();
        eprintln!("capture : {}", file.display());
        // Viser un élément de l'arbre par son numéro, cliquer, faire glisser, défiler.
        g.input(&Gesture::Click { at: Target::Element { element: 1 }, button: 1, count: 1 }).await.unwrap();
        g.input(&Gesture::Key { keys: "Escape".into() }).await.unwrap();
        assert!(g.input(&Gesture::Click { at: Target::Element { element: 100_000 }, button: 1, count: 1 }).await.is_err());
        g.input(&Gesture::Click { at: Target::Point { x: 720, y: 450 }, button: 1, count: 1 }).await.unwrap();
        g.input(&Gesture::Drag { at: Target::Point { x: 700, y: 440 }, to_x: 740, to_y: 460 }).await.unwrap();
        g.input(&Gesture::Scroll { at: Target::Point { x: 720, y: 450 }, dy: 2 }).await.unwrap();
        g.exec("pkill -f 'title=essai-willy'; rm -f /tmp/essai-willy", None, None, |_| {}).await.unwrap();
    }

    /// `cargo test --lib machine::tests::real_machine -- --ignored --nocapture`
    /// Un dossier du Mac donné machine allumée : visible dans `~/Mac`, en lecture seule, puis en
    /// écriture, puis retiré. Le dossier d'essai est dans `~/Willy` (seul ce qui est dans le
    /// dossier personnel peut être donné).
    #[cfg(target_os = "macos")]
    async fn check_folders(state: &Arc<AppState>, g: &guest::Guest) {
        let host = exchange_dir().parent().unwrap().join(format!("essai-dossier-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&host).unwrap();
        std::fs::write(host.join("lu.txt"), "bonjour du Mac").unwrap();
        let run = async |cmd: &str| g.exec(cmd, None, Some(Duration::from_secs(20)), |_| {}).await.unwrap();
        let (folder, when) = state.machine.share_folder(&state.data_dir, &host.to_string_lossy(), false).unwrap();
        eprintln!("dossier {} : {when}", folder.name);
        assert_eq!(when, "visible tout de suite");
        let path = format!("~/Mac/{}", folder.name);
        state.machine.folder_settled(&folder.name).await;
        assert_eq!(run(&format!("cat {path}/lu.txt")).await.output, "bonjour du Mac");
        let r = run(&format!("touch {path}/ecrit.txt")).await;
        assert_ne!(r.exit, Some(0), "écriture permise en lecture seule : {}", r.output);
        state.machine.share_folder(&state.data_dir, &host.to_string_lossy(), true).unwrap();
        state.machine.folder_settled(&folder.name).await;
        let r = run(&format!("echo de la machine > {path}/ecrit.txt")).await;
        assert_eq!(r.exit, Some(0), "{}", r.output);
        assert_eq!(std::fs::read_to_string(host.join("ecrit.txt")).unwrap().trim(), "de la machine");
        state.machine.unshare_folder(&state.data_dir, &folder.name).unwrap();
        let r = run(&format!("ls {path} 2>&1; ls ~/Mac")).await;
        eprintln!("après retrait : {}", r.output);
        assert!(!r.output.contains("lu.txt"), "toujours visible après retrait");
        std::fs::remove_dir_all(&host).ok();
    }

    /// Le réseau de la machine : tout passe par le proxy de l'app, qui le note, refuse les
    /// adresses du Mac, et coupe avec l'interrupteur (la carte réseau avec).
    #[cfg(target_os = "macos")]
    async fn check_network(state: &Arc<AppState>, g: &guest::Guest) {
        let dir = Paths::new(&state.data_dir).dir;
        let since = crate::clock::now_secs();
        let run = async |cmd: &str| g.exec(cmd, None, Some(Duration::from_secs(40)), |_| {}).await.unwrap().output;
        let code = "curl -sS -o /dev/null -w '%{http_code}' --max-time 20";
        state.machine.set_internet(&state.data_dir, true).unwrap();
        assert_eq!(run(&format!("{code} https://example.com")).await, "200", "HTTPS par le proxy");
        assert_eq!(run(&format!("{code} http://deb.debian.org/debian/")).await, "200", "HTTP par le proxy");
        assert_eq!(run(&format!("no_proxy= NO_PROXY= {code} http://127.0.0.1:1/")).await, "403", "adresse du Mac");
        let rows = network::summary(&dir, since);
        eprintln!("journal : {rows:?}");
        assert!(rows.iter().any(|r| r.host == "example.com" && r.blocked == 0));
        assert!(rows.iter().any(|r| r.host == "deb.debian.org"));
        assert!(rows.iter().any(|r| r.host == "127.0.0.1" && r.blocked == 1));

        state.machine.set_internet(&state.data_dir, false).unwrap();
        let cut = run(&format!("{code} https://example.com")).await;
        assert!(cut.contains("response 403"), "proxy coupé : {cut}");
        let direct = run(&format!("{code} --noproxy '*' https://example.com")).await;
        assert!(!direct.starts_with('2') && !direct.starts_with('3'), "carte débranchée : {direct}");
        state.machine.set_internet(&state.data_dir, true).unwrap();
        // Par le proxy, Internet revient tout de suite ; en direct, il faut que la machine
        // retrouve son adresse sur la carte rebranchée (jusqu'à une minute).
        assert_eq!(run(&format!("{code} https://example.com")).await, "200", "proxy rebranché");
        let mut direct = String::new();
        for _ in 0..30 {
            direct = run(&format!("{code} --noproxy '*' https://example.com")).await;
            if direct == "200" {
                break;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        if direct != "200" {
            eprintln!("{}", run("ip -br addr; ip route; networkctl 2>&1; cat /etc/resolv.conf; ls /etc/netplan /etc/network/interfaces.d 2>&1; journalctl -b --no-pager -n 30 -u systemd-networkd 2>&1").await);
        }
        assert_eq!(direct, "200", "carte rebranchée");
    }

    #[cfg(target_os = "macos")]
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "télécharge Debian et démarre une VM : plusieurs minutes"]
    async fn real_machine_boots_to_desktop_and_answers_through_willy_guest() {
        let real = RealMachine::open();
        let (state, dir) = (&real.state, &real.data);
        let wait = async |what: &str, minutes: u64, done: &dyn Fn(&Status) -> bool| {
            let until = tokio::time::Instant::now() + Duration::from_secs(minutes * 60);
            let mut last = String::new();
            loop {
                let s = state.machine.status(dir);
                let line = format!("{} {:?} {:?} prête={} installée={}", s.state, s.step, s.progress.map(|(d, t)| d * 100 / t.max(1)), s.ready, s.installed);
                if line != last {
                    eprintln!("[{what}] {line}");
                    last = line;
                }
                assert!(s.error.is_none(), "{what} : {:?}", s.error);
                if done(&s) {
                    return s;
                }
                assert!(tokio::time::Instant::now() < until, "{what} : trop long");
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        };
        Machine::prepare(state).unwrap();
        wait("préparation", 20, &|s| s.state != "preparing").await;
        Machine::start(state).await.unwrap();
        let s = wait("démarrage", 40, &|s| s.ready && s.installed).await;
        eprintln!("disque : {} Mo écrits", s.disk_used >> 20);
        let g = state.machine.guest().unwrap();
        check_guest(&g).await;
        check_network(state, &g).await;
        check_folders(state, &g).await;
        Machine::stop(state).await.unwrap();
        wait("arrêt", 2, &|s| s.state == "stopped").await;
    }
}
