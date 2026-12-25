//! macOS's own windows for choosing a file. They stay open beside 9Flow, so running flows go on meanwhile.

use std::path::PathBuf;

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSModalResponseOK, NSOpenPanel, NSSavePanel};
use objc2_foundation::NSString;
use winit::event_loop::EventLoopProxy;

use crate::AppEvent;
use crate::ui::Cmd;
use crate::{bots_ui, share_ui};

pub fn open(proxy: &EventLoopProxy<AppEvent>) {
    let main = MainThreadMarker::new().expect("windows are handled on the main thread");
    ask(NSOpenPanel::openPanel(main).into_super(), |path| Cmd::Share(share_ui::Cmd::Import(path)), proxy);
}

pub fn open_bot(proxy: &EventLoopProxy<AppEvent>) {
    let main = MainThreadMarker::new().expect("windows are handled on the main thread");
    ask(NSOpenPanel::openPanel(main).into_super(), |path| Cmd::Bots(bots_ui::Cmd::Picked(path)), proxy);
}

pub fn save(name: &str, extension: &str, then: impl Fn(PathBuf) -> Cmd + 'static, proxy: &EventLoopProxy<AppEvent>) {
    let main = MainThreadMarker::new().expect("windows are handled on the main thread");
    let panel = NSSavePanel::savePanel(main);
    // A slash would mean a folder.
    panel.setNameFieldStringValue(&NSString::from_str(&format!("{}.{extension}", name.replace(['/', ':'], "-"))));
    ask(panel, then, proxy);
}

fn ask(panel: Retained<NSSavePanel>, then: impl Fn(PathBuf) -> Cmd + 'static, proxy: &EventLoopProxy<AppEvent>) {
    let (proxy, chosen) = (proxy.clone(), panel.clone());
    let done = block2::RcBlock::new(move |answer| {
        let path = chosen.URL().and_then(|url| url.path());
        if let Some(path) = path.filter(|_| answer == NSModalResponseOK) {
            let _ = proxy.send_event(AppEvent::Picked(then(path.to_string().into())));
        }
    });
    panel.beginWithCompletionHandler(&done);
}
