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
mod paths;
mod power;
mod prepare;
#[cfg(target_os = "macos")]
pub mod screen;
mod seed;
pub mod snapshots;
pub mod tools;
#[cfg(target_os = "macos")]
mod vz;

pub use config::Config;
pub use paths::{Paths, exchange_dir};

#[cfg(test)]
use crate::state::AppState;
use anyhow::Result;
use paths::allocated;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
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

/// Les dossiers donnés, au format du partage : nom, dossier, lecture seule.
fn folder_shares(list: &[folders::Folder]) -> Vec<(String, PathBuf, bool)> {
    list.iter().map(|f| (f.name.clone(), PathBuf::from(&f.path), !f.write)).collect()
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
}

#[cfg(target_os = "macos")]
fn supported() -> bool {
    vz::supported()
}

#[cfg(not(target_os = "macos"))]
fn supported() -> bool {
    false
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
    use std::time::Duration;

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
    fn status_of_a_new_machine_is_absent() {
        let dir = crate::testing::temp_dir();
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
                let line = format!(
                    "{} {:?} {:?} prête={} installée={}",
                    s.state,
                    s.step,
                    s.progress.map(|(d, t)| d * 100 / t.max(1)),
                    s.ready,
                    s.installed
                );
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
