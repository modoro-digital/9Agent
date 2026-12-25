//! Puts macOS's three window buttons in the middle of the row of tabs. macOS puts them back whenever the window changes, so
//! this is asked for with every frame and does nothing if they are in place.

use objc2_app_kit::{NSView, NSWindowButton};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

const LEFT: f64 = 14.;
const STEP: f64 = 20.;

pub fn place_buttons(window: &Window, height: f64) {
    let Ok(RawWindowHandle::AppKit(handle)) = window.window_handle().map(|h| h.as_raw()) else { return };
    // SAFETY: winit's view, alive as long as `window`, on the main thread.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    let Some(window) = view.window() else { return };
    let kinds = [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton];
    for (n, kind) in kinds.into_iter().enumerate() {
        let Some(button) = window.standardWindowButton(kind) else { return };
        // SAFETY: only read and moved here, on the main thread.
        let Some(bar) = (unsafe { button.superview() }).and_then(|v| unsafe { v.superview() }) else { return };
        let mut frame = bar.frame();
        if frame.size.height != height {
            frame.size.height = height;
            frame.origin.y = window.frame().size.height - height;
            bar.setFrame(frame);
        }
        let mut at = button.frame().origin;
        let to = (LEFT + n as f64 * STEP, (height - button.frame().size.height) / 2.);
        if (at.x, at.y) != to {
            (at.x, at.y) = to;
            button.setFrameOrigin(at);
        }
    }
}
