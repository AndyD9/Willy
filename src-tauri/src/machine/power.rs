//! Démarrer la machine, l'arrêter, la mettre en pause, en prendre un instantané, et ce qui a besoin
//! d'elle allumée. Ailleurs que sur macOS, des bouchons.

use super::{
    BOOT_SCRIPT, Config, Machine, Paths, SCREEN, STATE_BOOTED, STATE_INSTALLED, STATE_SEEN, TAG_EXCHANGE, TAG_MEMORY, TAG_SYSTEM,
    exchange_dir, folder_shares, guest, network, seed, snapshots, tools,
};
#[cfg(target_os = "macos")]
use super::{screen, vz};
use crate::state::AppState;
use anyhow::{Result, anyhow, bail};
use std::sync::Arc;
use std::time::Duration;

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

#[cfg(target_os = "macos")]
impl Machine {
    pub(super) fn vm(&self) -> Option<Arc<vz::Vm>> {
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
                notice(if status.installed {
                    "Démarrage de la machine…"
                } else {
                    "Premier démarrage de la machine : installation du bureau, plusieurs minutes…"
                });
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
