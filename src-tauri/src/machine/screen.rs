//! L'écran de la machine en direct : une fenêtre native avec `VZVirtualMachineView`. Tant que
//! l'utilisateur regarde, un calque transparent posé sur l'écran arrête sa souris et son clavier ;
//! quand il prend la main, le calque s'efface et la vue transmet ses gestes à la machine.
//!
//! AppKit ne se touche que depuis le fil principal : chaque fonction publique y envoie son
//! travail (`run_on_main_thread`) et peut donc être appelée de partout.

use super::vz::Vm;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSBackingStoreType, NSView, NSWindow, NSWindowDelegate, NSWindowStyleMask};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};
use objc2_virtualization::VZVirtualMachineView;
use std::cell::RefCell;
use std::sync::{Arc, OnceLock};
use tauri::AppHandle;

const TITLE: &str = "Machine de Willy";
/// L'écran de la machine, et la taille de la fenêtre à l'ouverture : les quatre cinquièmes.
const SCREEN: (f64, f64) = (super::SCREEN.0 as f64, super::SCREEN.1 as f64);
const OPEN_SIZE: (f64, f64) = (SCREEN.0 * 0.8, SCREEN.1 * 0.8);

struct Hooks {
    app: AppHandle,
    /// Appelé quand l'utilisateur ferme la fenêtre.
    on_close: Box<dyn Fn() + Send + Sync>,
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();

/// À appeler une fois, au lancement de l'app.
pub fn init(app: AppHandle, on_close: impl Fn() + Send + Sync + 'static) {
    let _ = HOOKS.set(Hooks { app, on_close: Box::new(on_close) });
}

struct Window {
    window: Retained<NSWindow>,
    view: Retained<VZVirtualMachineView>,
    shield: Retained<NSView>,
    _delegate: Retained<Delegate>,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WillyScreenDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            if let Some(h) = HOOKS.get() {
                (h.on_close)();
            }
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

fn on_main(f: impl FnOnce(MainThreadMarker) + Send + 'static) {
    let Some(h) = HOOKS.get() else { return };
    let _ = h.app.run_on_main_thread(move || {
        if let Some(mtm) = MainThreadMarker::new() {
            f(mtm);
        }
    });
}

fn create(mtm: MainThreadMarker) -> Window {
    let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(OPEN_SIZE.0, OPEN_SIZE.1));
    let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable | NSWindowStyleMask::Resizable;
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), frame, style, NSBackingStoreType::Buffered, false)
    };
    let fill = NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable;
    let view = unsafe { VZVirtualMachineView::initWithFrame(VZVirtualMachineView::alloc(mtm), frame) };
    view.setAutoresizingMask(fill);
    // Calque vide au-dessus de l'écran : c'est lui que la souris touche, et il ne transmet rien.
    let shield = NSView::initWithFrame(NSView::alloc(mtm), frame);
    shield.setAutoresizingMask(fill);
    let content = NSView::initWithFrame(NSView::alloc(mtm), frame);
    content.addSubview(&view);
    content.addSubview(&shield);
    let delegate = Delegate::new(mtm);
    unsafe {
        // Gardée pour être rouverte : fermer la fenêtre la cache seulement.
        window.setReleasedWhenClosed(false);
        window.setContentView(Some(&content));
        window.setContentAspectRatio(NSSize::new(SCREEN.0, SCREEN.1));
        window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        window.setFrameAutosaveName(&NSString::from_str("WillyMachineScreen"));
    }
    window.center();
    Window { window, view, shield, _delegate: delegate }
}

fn apply_control(w: &Window, control: bool) {
    w.shield.setHidden(control);
    unsafe { w.view.setCapturesSystemKeys(control) };
    let title = if control { format!("{TITLE} — tu as la main") } else { format!("{TITLE} — tu regardes") };
    w.window.setTitle(&NSString::from_str(&title));
    w.window.makeFirstResponder(if control { Some(&w.view) } else { None });
}

/// Ouvre (ou ramène devant) la fenêtre sur la machine `vm`.
pub fn show(vm: Arc<Vm>, control: bool) {
    on_main(move |mtm| {
        WINDOW.with_borrow_mut(|slot| {
            let w = slot.get_or_insert_with(|| create(mtm));
            vm.attach(&w.view);
            apply_control(w, control);
            w.window.makeKeyAndOrderFront(None);
        });
    });
}

/// Passe la fenêtre ouverte en mode « regarder » ou « avoir la main ».
pub fn set_control(control: bool) {
    on_main(move |_| {
        WINDOW.with_borrow(|slot| {
            if let Some(w) = slot {
                apply_control(w, control);
                if control {
                    w.window.makeKeyAndOrderFront(None);
                }
            }
        });
    });
}

/// Ferme la fenêtre et la détache de la machine (qui s'arrête).
pub fn close() {
    on_main(|_| {
        WINDOW.with_borrow(|slot| {
            if let Some(w) = slot {
                unsafe { w.view.setVirtualMachine(None) };
                if w.window.isVisible() {
                    w.window.close();
                }
            }
        });
    });
}

