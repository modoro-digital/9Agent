//! Working without a window on macOS: the icon in the menu bar, staying awake, and coming to the front.
//!
//! Left out on purpose: waking a sleeping computer. Only macOS or the person should decide that.

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSApplicationDidBecomeActiveNotification, NSView};
use objc2_foundation::{NSActivityOptions, NSNotificationCenter, NSProcessInfo, NSString};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use winit::event_loop::EventLoopProxy;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use crate::AppEvent;
use crate::lang::tr;

const ICON: &[u8] = include_bytes!("../assets/logo/macos/9Flow.iconset/icon_32x32@2x.png");

/// What macOS is asked for while 9Flow is open.
#[derive(Clone, Copy, PartialEq)]
pub enum Need {
    Nothing,
    /// Not to be slowed down behind other windows. The computer may still sleep.
    Speed,
    /// Not to sleep either.
    Awake,
}

pub struct Background {
    /// Goes away when dropped.
    _tray: TrayIcon,
    status: MenuItem,
    stop: MenuItem,
    open: MenuItem,
    quit: MenuItem,
    said: String,
    need: Need,
    activity: Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

impl Background {
    pub fn start(proxy: &EventLoopProxy<AppEvent>) -> Result<Self, String> {
        let (status, stop) =
            (MenuItem::new("", false, None), MenuItem::new(tr!("Stop the running flows"), false, None));
        let (open, quit) = (MenuItem::new(tr!("Open 9Flow"), true, None), MenuItem::new(tr!("Quit 9Flow"), true, None));
        let line = PredefinedMenuItem::separator();
        let menu = Menu::with_items(&[&status, &open, &stop, &line, &quit]).map_err(|e| e.to_string())?;
        let ids = [open.id(), stop.id(), quit.id()].map(|id| id.clone());
        let send = proxy.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
            let event = match ids.iter().position(|id| *id == event.id) {
                Some(0) => AppEvent::Show,
                Some(1) => AppEvent::StopFlows,
                Some(2) => AppEvent::Quit,
                _ => return,
            };
            let _ = send.send_event(event);
        })));
        let image = image::load_from_memory(ICON).map_err(|e| e.to_string())?.into_rgba8();
        let (width, height) = image.dimensions();
        let icon = Icon::from_rgba(image.into_raw(), width, height).map_err(|e| e.to_string())?;
        let tray = TrayIconBuilder::new().with_menu(Box::new(menu)).with_icon(icon).with_tooltip("9Flow").build();

        let send = proxy.clone();
        let block = block2::RcBlock::new(move |_| drop(send.send_event(AppEvent::Activated)));
        // SAFETY: the block may run on any thread, and all it holds is an event loop proxy, which may too.
        // It stays registered until 9Flow ends.
        unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(NSApplicationDidBecomeActiveNotification),
                None,
                None,
                &block,
            );
        }
        let _tray = tray.map_err(|e| e.to_string())?;
        Ok(Self { _tray, status, stop, open, quit, said: String::new(), need: Need::Nothing, activity: None })
    }

    /// `running` names what is at work. Called often, so it does nothing if nothing changed.
    pub fn update(&mut self, running: &[&str], need: Need) {
        let said =
            if running.is_empty() { tr!("No flow is running").into() } else { tr!("Running: {}", running.join(", ")) };
        if said != self.said {
            self.status.set_text(&said);
            // The language may have changed too.
            self.open.set_text(tr!("Open 9Flow"));
            self.stop.set_text(tr!("Stop the running flows"));
            self.quit.set_text(tr!("Quit 9Flow"));
            self.stop.set_enabled(!running.is_empty());
            self.said = said;
        }
        if need == self.need {
            return;
        }
        self.need = need;
        let info = NSProcessInfo::processInfo();
        if let Some(old) = self.activity.take() {
            // SAFETY: it came from `beginActivity` and is ended once.
            unsafe { info.endActivity(&old) };
        }
        let options = match need {
            Need::Nothing => return,
            Need::Speed => NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
            Need::Awake => NSActivityOptions::UserInitiated,
        };
        let why = NSString::from_str("Running flows");
        self.activity = Some(info.beginActivityWithOptions_reason(options, &why));
    }
}

/// Without a window, the menu bar icon is enough; the Dock is for programs one can see.
pub fn in_dock(yes: bool) {
    let main = MainThreadMarker::new().expect("windows are handled on the main thread");
    let policy = if yes { NSApplicationActivationPolicy::Regular } else { NSApplicationActivationPolicy::Accessory };
    NSApplication::sharedApplication(main).setActivationPolicy(policy);
}

/// Shows the window above others while the keyboard stays with the program the person is typing in.
pub fn show_quietly(window: &Window) {
    let Ok(RawWindowHandle::AppKit(handle)) = window.window_handle().map(|h| h.as_raw()) else { return };
    // SAFETY: winit's view, alive as long as `window`, on the main thread.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    if let Some(window) = view.window() {
        window.orderFrontRegardless();
    }
}
