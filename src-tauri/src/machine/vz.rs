//! Virtualization.framework : la configuration de la VM et ses commandes (démarrer, arrêter,
//! mettre en pause). Le framework impose qu'une VM ne soit touchée que depuis sa file (dispatch
//! queue) : tout passe par `on_queue`.

use anyhow::{Result, anyhow};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSError, NSObject, NSObjectProtocol, NSString, NSURL};
use objc2_virtualization::*;
use std::os::fd::{FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;

const GIB: u64 = 1 << 30;

/// Rappel de fin d'une opération du framework : l'erreur, ou null si elle a réussi.
type Done = block2::DynBlock<dyn Fn(*mut NSError)>;

/// Tout ce qu'il faut pour construire la VM.
pub struct Spec {
    pub cpus: u32,
    pub memory_gb: u32,
    pub disk: PathBuf,
    /// Configuration du premier démarrage (cloud-init), en lecture seule.
    pub seed: Option<PathBuf>,
    pub efi_vars: PathBuf,
    pub machine_id: PathBuf,
    pub mac: String,
    /// Fichier où va la console série (`hvc0`).
    pub console: PathBuf,
    /// Dossiers partagés : étiquette vue par la machine, dossier du Mac, lecture seule.
    pub shares: Vec<(&'static str, PathBuf, bool)>,
    /// Dossiers du Mac donnés à la machine, sous une même étiquette (`folders::TAG_MAC`) : nom
    /// vu par la machine, dossier du Mac, lecture seule. Ils changent machine allumée.
    pub folders: Vec<(String, PathBuf, bool)>,
    pub screen: (u32, u32),
    /// Carte réseau branchée au démarrage (l'interrupteur Internet, voir `Vm::set_network`).
    pub network: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Stopped,
    Starting,
    Running,
    Pausing,
    Paused,
    Resuming,
    Stopping,
    Error,
}

/// Un objet du framework, déplacé d'un fil à l'autre mais utilisé seulement sur la file de la VM.
struct OnQueue<T>(T);
unsafe impl<T> Send for OnQueue<T> {}
unsafe impl<T> Sync for OnQueue<T> {}

pub struct Vm {
    queue: DispatchRetained<DispatchQueue>,
    vm: Arc<OnQueue<Retained<VZVirtualMachine>>>,
    /// Délégués des prises ouvertes à la machine (`listen`) : le framework ne les retient pas.
    listeners: Mutex<Vec<OnQueue<Retained<Listener>>>>,
}

/// Connexions ouvertes par la machine vers l'app, rendues en descripteurs (copies).
pub type Incoming = tokio::sync::mpsc::UnboundedReceiver<OwnedFd>;

pub struct ListenerIvars {
    tx: tokio::sync::mpsc::UnboundedSender<OwnedFd>,
}

define_class!(
    // Appelé sur la file de la VM quand la machine ouvre une connexion vers un port écouté.
    #[unsafe(super(NSObject))]
    #[name = "WillyVsockListener"]
    #[ivars = ListenerIvars]
    pub struct Listener;

    unsafe impl NSObjectProtocol for Listener {}

    unsafe impl VZVirtioSocketListenerDelegate for Listener {
        #[unsafe(method(listener:shouldAcceptNewConnection:fromSocketDevice:))]
        fn should_accept(&self, _listener: &VZVirtioSocketListener, connection: &VZVirtioSocketConnection, _device: &VZVirtioSocketDevice) -> bool {
            let fd = unsafe { libc::dup(connection.fileDescriptor()) };
            fd >= 0 && self.ivars().tx.send(unsafe { OwnedFd::from_raw_fd(fd) }).is_ok()
        }
    }
);

fn nat() -> Retained<VZNetworkDeviceAttachment> {
    Retained::into_super(unsafe { VZNATNetworkDeviceAttachment::new() })
}

/// La machine peut-elle tourner ici : Apple Silicon (l'image est arm64), macOS 14 au moins
/// (l'app, elle, démarre dès macOS 11) et hyperviseur disponible. Vérifié avant tout appel au
/// framework, dont des classes manquent sur les macOS plus anciens.
pub fn supported() -> bool {
    use objc2_foundation::{NSOperatingSystemVersion, NSProcessInfo};
    let recent = NSProcessInfo::processInfo()
        .isOperatingSystemAtLeastVersion(NSOperatingSystemVersion { majorVersion: 14, minorVersion: 0, patchVersion: 0 });
    cfg!(target_arch = "aarch64") && recent && unsafe { VZVirtualMachine::isSupported() }
}

/// Les dossiers du Mac donnés à la machine, en un seul partage. Un nom que le framework refuse
/// (il lèverait une exception) est laissé de côté.
fn folders_share(folders: &[(String, PathBuf, bool)]) -> Retained<VZMultipleDirectoryShare> {
    let (mut names, mut dirs) = (Vec::new(), Vec::new());
    for (name, path, read_only) in folders {
        let name = NSString::from_str(name);
        if unsafe { VZMultipleDirectoryShare::validateName_error(&name) }.is_err() {
            eprintln!("dossier non partagé, nom refusé : {name}");
            continue;
        }
        names.push(name);
        dirs.push(unsafe { VZSharedDirectory::initWithURL_readOnly(VZSharedDirectory::alloc(), &url(path), *read_only) });
    }
    let refs: Vec<&NSString> = names.iter().map(|n| &**n).collect();
    let dict = NSDictionary::from_retained_objects(&refs, &dirs);
    unsafe { VZMultipleDirectoryShare::initWithDirectories(VZMultipleDirectoryShare::alloc(), &dict) }
}

fn url(p: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()))
}

fn ns_error(e: &NSError) -> anyhow::Error {
    anyhow!("{}", e.localizedDescription())
}

/// Identifiant de la machine, tiré une fois et gardé : l'EFI et le système invité y tiennent.
fn machine_id(path: &Path) -> Result<Retained<VZGenericMachineIdentifier>> {
    if let Ok(bytes) = std::fs::read(path)
        && let Some(id) = unsafe {
            VZGenericMachineIdentifier::initWithDataRepresentation(VZGenericMachineIdentifier::alloc(), &NSData::with_bytes(&bytes))
        }
    {
        return Ok(id);
    }
    let id = unsafe { VZGenericMachineIdentifier::new() };
    std::fs::write(path, unsafe { id.dataRepresentation() }.to_vec())?;
    Ok(id)
}

/// Variables EFI : créées au premier démarrage, gardées ensuite (ordre de démarrage).
fn efi_vars(path: &Path) -> Result<Retained<VZEFIVariableStore>> {
    unsafe {
        if path.exists() {
            Ok(VZEFIVariableStore::initWithURL(VZEFIVariableStore::alloc(), &url(path)))
        } else {
            VZEFIVariableStore::initCreatingVariableStoreAtURL_options_error(
                VZEFIVariableStore::alloc(),
                &url(path),
                VZEFIVariableStoreInitializationOptions::empty(),
            )
            .map_err(|e| ns_error(&e))
        }
    }
}

fn block_device(path: &Path, read_only: bool) -> Result<Retained<VZStorageDeviceConfiguration>> {
    unsafe {
        // Mise en cache par macOS et écritures synchronisées : le réglage qui évite d'abîmer un
        // système de fichiers ext4 si l'app s'arrête mal.
        let attachment = VZDiskImageStorageDeviceAttachment::initWithURL_readOnly_cachingMode_synchronizationMode_error(
            VZDiskImageStorageDeviceAttachment::alloc(),
            &url(path),
            read_only,
            VZDiskImageCachingMode::Cached,
            VZDiskImageSynchronizationMode::Full,
        )
        .map_err(|e| ns_error(&e))?;
        let device = VZVirtioBlockDeviceConfiguration::initWithAttachment(VZVirtioBlockDeviceConfiguration::alloc(), &attachment);
        Ok(Retained::into_super(device))
    }
}

fn configuration(spec: &Spec) -> Result<Retained<VZVirtualMachineConfiguration>> {
    unsafe {
        let c = VZVirtualMachineConfiguration::new();
        c.setCPUCount(spec.cpus as usize);
        c.setMemorySize(spec.memory_gb as u64 * GIB);

        let platform = VZGenericPlatformConfiguration::new();
        let id = machine_id(&spec.machine_id)?;
        platform.setMachineIdentifier(&id);
        c.setPlatform(&platform);

        let boot = VZEFIBootLoader::new();
        boot.setVariableStore(Some(&*efi_vars(&spec.efi_vars)?));
        c.setBootLoader(Some(&boot));

        let mut disks = vec![block_device(&spec.disk, false)?];
        if let Some(seed) = &spec.seed {
            disks.push(block_device(seed, true)?);
        }
        c.setStorageDevices(&NSArray::from_retained_slice(&disks));

        let net = VZVirtioNetworkDeviceConfiguration::new();
        if spec.network {
            net.setAttachment(Some(&nat()));
        }
        if let Some(mac) = VZMACAddress::initWithString(VZMACAddress::alloc(), &NSString::from_str(&spec.mac)) {
            net.setMACAddress(&mac);
        }
        c.setNetworkDevices(&NSArray::from_retained_slice(&[Retained::into_super(net)]));

        let gpu = VZVirtioGraphicsDeviceConfiguration::new();
        let (w, h) = spec.screen;
        let scanout = VZVirtioGraphicsScanoutConfiguration::initWithWidthInPixels_heightInPixels(
            VZVirtioGraphicsScanoutConfiguration::alloc(),
            w as isize,
            h as isize,
        );
        gpu.setScanouts(&NSArray::from_retained_slice(&[scanout]));
        c.setGraphicsDevices(&NSArray::from_retained_slice(&[Retained::into_super(gpu)]));
        c.setKeyboards(&NSArray::from_retained_slice(&[Retained::into_super(VZUSBKeyboardConfiguration::new())]));
        c.setPointingDevices(&NSArray::from_retained_slice(&[Retained::into_super(
            VZUSBScreenCoordinatePointingDeviceConfiguration::new(),
        )]));

        let mut shares: Vec<Retained<VZDirectorySharingDeviceConfiguration>> = spec
            .shares
            .iter()
            .map(|(tag, path, read_only)| {
                let fs = VZVirtioFileSystemDeviceConfiguration::initWithTag(
                    VZVirtioFileSystemDeviceConfiguration::alloc(),
                    &NSString::from_str(tag),
                );
                let dir = VZSharedDirectory::initWithURL_readOnly(VZSharedDirectory::alloc(), &url(path), *read_only);
                let share = VZSingleDirectoryShare::initWithDirectory(VZSingleDirectoryShare::alloc(), &dir);
                fs.setShare(Some(&share));
                Retained::into_super(fs)
            })
            .collect();
        let mac = VZVirtioFileSystemDeviceConfiguration::initWithTag(
            VZVirtioFileSystemDeviceConfiguration::alloc(),
            &NSString::from_str(super::folders::TAG_MAC),
        );
        mac.setShare(Some(&folders_share(&spec.folders)));
        shares.push(Retained::into_super(mac));
        c.setDirectorySharingDevices(&NSArray::from_retained_slice(&shares));

        // La prise vsock : l'app y parle à `willy-guest` (voir `Vm::connect`).
        c.setSocketDevices(&NSArray::from_retained_slice(&[Retained::into_super(VZVirtioSocketDeviceConfiguration::new())]));
        c.setEntropyDevices(&NSArray::from_retained_slice(&[Retained::into_super(VZVirtioEntropyDeviceConfiguration::new())]));
        c.setMemoryBalloonDevices(&NSArray::from_retained_slice(&[Retained::into_super(
            VZVirtioTraditionalMemoryBalloonDeviceConfiguration::new(),
        )]));

        let console = VZFileSerialPortAttachment::initWithURL_append_error(VZFileSerialPortAttachment::alloc(), &url(&spec.console), true)
            .map_err(|e| ns_error(&e))?;
        let port = VZVirtioConsoleDeviceSerialPortConfiguration::new();
        port.setAttachment(Some(&console));
        c.setSerialPorts(&NSArray::from_retained_slice(&[Retained::into_super(port)]));

        c.validateWithError().map_err(|e| ns_error(&e))?;
        Ok(c)
    }
}

impl Vm {
    /// Construit la VM, arrêtée.
    pub fn create(spec: &Spec) -> Result<Vm> {
        let config = OnQueue(configuration(spec)?);
        let queue = DispatchQueue::new(&format!("{}.machine", crate::app_id::ID), None);
        let mut vm = None;
        let q = queue.clone();
        queue.exec_sync(|| {
            let config = config;
            let created = unsafe { VZVirtualMachine::initWithConfiguration_queue(VZVirtualMachine::alloc(), &config.0, &q) };
            vm = Some(OnQueue(created));
        });
        let vm = vm.ok_or_else(|| anyhow!("création de la machine impossible"))?;
        Ok(Vm { queue, vm: Arc::new(vm), listeners: Mutex::default() })
    }

    fn on_queue<R: Send>(&self, f: impl FnOnce(&VZVirtualMachine) -> R + Send) -> R {
        let mut out = None;
        let vm = &self.vm;
        self.queue.exec_sync(|| out = Some(f(&vm.0)));
        out.expect("la file de la machine a rendu la main sans résultat")
    }

    pub fn state(&self) -> State {
        let s = self.on_queue(|vm| unsafe { vm.state() });
        match s {
            VZVirtualMachineState::Stopped => State::Stopped,
            VZVirtualMachineState::Running => State::Running,
            VZVirtualMachineState::Paused => State::Paused,
            VZVirtualMachineState::Starting => State::Starting,
            VZVirtualMachineState::Pausing => State::Pausing,
            VZVirtualMachineState::Resuming => State::Resuming,
            VZVirtualMachineState::Stopping => State::Stopping,
            VZVirtualMachineState::Saving => State::Pausing,
            VZVirtualMachineState::Restoring => State::Resuming,
            _ => State::Error,
        }
    }

    /// Lance une opération à rappel du framework et attend son résultat.
    async fn call(&self, op: fn(&VZVirtualMachine, &Done)) -> Result<()> {
        let (tx, rx) = oneshot::channel::<Result<()>>();
        let tx = Mutex::new(Some(tx));
        let vm = self.vm.clone();
        self.queue.exec_async(move || {
            let block = RcBlock::new(move |err: *mut NSError| {
                let result = match unsafe { err.as_ref() } {
                    Some(e) => Err(ns_error(e)),
                    None => Ok(()),
                };
                if let Some(tx) = tx.lock().unwrap().take() {
                    let _ = tx.send(result);
                }
            });
            op(&vm.0, &block);
        });
        rx.await.map_err(|_| anyhow!("la machine n'a pas répondu"))?
    }

    pub async fn start(&self) -> Result<()> {
        self.call(|vm, done| unsafe { vm.startWithCompletionHandler(done) }).await
    }

    pub async fn pause(&self) -> Result<()> {
        self.call(|vm, done| unsafe { vm.pauseWithCompletionHandler(done) }).await
    }

    pub async fn resume(&self) -> Result<()> {
        self.call(|vm, done| unsafe { vm.resumeWithCompletionHandler(done) }).await
    }

    /// Arrêt brutal, comme une coupure de courant : en dernier recours.
    pub async fn force_stop(&self) -> Result<()> {
        self.call(|vm, done| unsafe { vm.stopWithCompletionHandler(done) }).await
    }

    /// Ouvre une connexion vsock vers un port de la machine. Le descripteur rendu est une copie :
    /// il reste valable après que le framework a libéré sa connexion.
    pub async fn connect(&self, port: u32) -> Result<OwnedFd> {
        let (tx, rx) = oneshot::channel::<Result<OwnedFd>>();
        let tx = Arc::new(Mutex::new(Some(tx)));
        let vm = self.vm.clone();
        self.queue.exec_async(move || {
            let reply = move |r: Result<OwnedFd>| {
                if let Some(tx) = tx.lock().unwrap().take() {
                    let _ = tx.send(r);
                }
            };
            let Some(device) = (unsafe { vm.0.socketDevices() }).firstObject() else {
                return reply(Err(anyhow!("la machine n'a pas de prise vsock")));
            };
            // La seule prise de la configuration est une prise virtio.
            let device: Retained<VZVirtioSocketDevice> = unsafe { Retained::cast_unchecked(device) };
            let block = RcBlock::new(move |conn: *mut VZVirtioSocketConnection, err: *mut NSError| {
                reply(match (unsafe { conn.as_ref() }, unsafe { err.as_ref() }) {
                    (Some(conn), _) => {
                        let fd = unsafe { libc::dup(conn.fileDescriptor()) };
                        if fd < 0 {
                            Err(std::io::Error::last_os_error().into())
                        } else {
                            Ok(unsafe { OwnedFd::from_raw_fd(fd) })
                        }
                    }
                    (None, Some(e)) => Err(ns_error(e)),
                    (None, None) => Err(anyhow!("connexion vsock refusée")),
                })
            });
            unsafe { device.connectToPort_completionHandler(port, &block) };
        });
        rx.await.map_err(|_| anyhow!("la machine n'a pas répondu"))?
    }

    /// Écoute un port vsock : les connexions que la machine y ouvre arrivent dans le récepteur.
    pub fn listen(&self, port: u32) -> Result<Incoming> {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let listener = self.on_queue(move |vm| {
            let device = unsafe { vm.socketDevices() }.firstObject()?;
            let device: Retained<VZVirtioSocketDevice> = unsafe { Retained::cast_unchecked(device) };
            let delegate: Retained<Listener> = unsafe { msg_send![super(Listener::alloc().set_ivars(ListenerIvars { tx })), init] };
            let listener = unsafe { VZVirtioSocketListener::new() };
            unsafe {
                listener.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
                device.setSocketListener_forPort(&listener, port);
            }
            Some(OnQueue(delegate))
        });
        let listener = listener.ok_or_else(|| anyhow!("la machine n'a pas de prise vsock"))?;
        self.listeners.lock().unwrap().push(listener);
        Ok(rx)
    }

    /// Branche ou débranche la carte réseau, machine allumée : la machine voit un câble qu'on
    /// retire ou qu'on remet.
    pub fn set_network(&self, on: bool) {
        self.on_queue(move |vm| {
            if let Some(net) = unsafe { vm.networkDevices() }.firstObject() {
                let attachment = on.then(nat);
                unsafe { net.setAttachment(attachment.as_deref()) };
            }
        });
    }

    /// Remplace les dossiers du Mac donnés à la machine allumée. Faux si elle n'a pas l'appareil
    /// (démarrée avant lui) : ce sera pour son prochain démarrage.
    pub fn set_folders(&self, folders: Vec<(String, PathBuf, bool)>) -> bool {
        self.on_queue(move |vm| {
            for device in unsafe { vm.directorySharingDevices() }.iter() {
                let Ok(fs) = device.downcast::<VZVirtioFileSystemDevice>() else { continue };
                if unsafe { fs.tag() }.to_string() == super::folders::TAG_MAC {
                    unsafe { fs.setShare(Some(&folders_share(&folders))) };
                    return true;
                }
            }
            false
        })
    }

    /// Montre la machine dans `view`, sur le fil principal (voir `screen.rs`).
    pub fn attach(&self, view: &VZVirtualMachineView) {
        unsafe { view.setVirtualMachine(Some(&self.vm.0)) };
    }

    /// Demande au système invité de s'éteindre (bouton d'alimentation).
    pub fn request_stop(&self) -> Result<()> {
        self.on_queue(|vm| unsafe { vm.requestStopWithError() }.map_err(|e| ns_error(&e)))
    }
}
