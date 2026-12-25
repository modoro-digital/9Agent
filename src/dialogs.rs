//! macOS's own windows for choosing a file. They stay open beside 9Flow, so running flows go on meanwhile.

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSModalResponseOK, NSOpenPanel, NSSavePanel};
use objc2_foundation::NSString;
use winit::event_loop::EventLoopProxy;

use crate::AppEvent;
use crate::share::EXTENSION;
use crate::share_ui::Cmd;

pub fn open(proxy: &EventLoopProxy<AppEvent>) {
    let main = MainThreadMarker::new().expect("windows are handled on the main thread");
    ask(NSOpenPanel::openPanel(main).into_super(), Cmd::Import, proxy);
}

pub fn save(name: &str, proxy: &EventLoopProxy<AppEvent>) {
    let main = MainThreadMarker::new().expect("windows are handled on the main thread");
    let panel = NSSavePanel::savePanel(main);
    // A slash would mean a folder.
    panel.setNameFieldStringValue(&NSString::from_str(&format!("{}.{EXTENSION}", name.replace(['/', ':'], "-"))));
    ask(panel, Cmd::Export, proxy);
}

fn ask(panel: Retained<NSSavePanel>, then: fn(std::path::PathBuf) -> Cmd, proxy: &EventLoopProxy<AppEvent>) {
    let (proxy, chosen) = (proxy.clone(), panel.clone());
    let done = block2::RcBlock::new(move |answer| {
        let path = chosen.URL().and_then(|url| url.path());
        if let Some(path) = path.filter(|_| answer == NSModalResponseOK) {
            let _ = proxy.send_event(AppEvent::Picked(then(path.to_string().into())));
        }
    });
    panel.beginWithCompletionHandler(&done);
}
