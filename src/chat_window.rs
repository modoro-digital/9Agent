//! The chat in a window of its own, beside the browser or on another screen. Both windows show the same conversation.
//!
//! It is there only while the person has it open, since a second window costs graphics memory.
//! Left out: a picture of the page, which the browser's own window shows, and where the window stood the last time.

use std::rc::Rc;

use egui_glow::EguiGlow;
use servo::{RenderingContext, WindowRenderingContext};
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::{Window, WindowId};

use crate::chat;
use crate::look;
use crate::tab::Tab;
use crate::ui::Shell;

const SIZE: LogicalSize<f64> = LogicalSize::new(460., 760.);
const LEAST: LogicalSize<f64> = LogicalSize::new(320., 400.);

pub struct ChatWindow {
    // Dropped in this order: what is drawn before the window it is drawn in.
    egui: EguiGlow,
    context: Rc<WindowRenderingContext>,
    window: Window,
    /// Something changed. The field at the bottom finds its place only in the frame after that.
    again: bool,
}

impl ChatWindow {
    /// `front` gives it the keyboard, which only the person may ask for. Another window's graphics are current afterwards.
    pub fn open(event_loop: &ActiveEventLoop, browser: &Window, front: bool) -> Result<Self, String> {
        let mut attributes = Window::default_attributes()
            .with_title("9Flow Chat")
            .with_inner_size(SIZE)
            .with_min_inner_size(LEAST)
            .with_active(front);
        if let Some(at) = beside(browser) {
            attributes = attributes.with_position(at);
        }
        let window = event_loop.create_window(attributes).map_err(|e| e.to_string())?;
        window.set_ime_allowed(true);
        let display = event_loop.display_handle().map_err(|e| e.to_string())?;
        let handle = window.window_handle().map_err(|e| e.to_string())?;
        let context =
            WindowRenderingContext::new(display, handle, window.inner_size()).map_err(|e| format!("{e:?}"))?;
        context.make_current().map_err(|e| format!("{e:?}"))?;
        let egui = EguiGlow::new(event_loop, context.glow_gl_api(), None, None, false);
        look::start(&egui.egui_ctx);
        window.request_redraw();
        Ok(Self { egui, context: Rc::new(context), window, again: true })
    }

    pub fn is(&self, id: WindowId) -> bool {
        self.window.id() == id
    }

    pub fn redraw(&mut self) {
        self.again = true;
        self.window.request_redraw();
    }

    pub fn input(&mut self, event: &WindowEvent) {
        if let WindowEvent::Resized(size) = event
            && size.width > 0
            && size.height > 0
        {
            self.context.resize(*size);
        }
        let _ = self.egui.on_window_event(&self.window, event);
        self.redraw();
    }

    /// Returns whether the person closed it with the keyboard. Another window's graphics are current afterwards.
    pub fn draw(&mut self, shell: &mut Shell, tabs: &[Tab]) -> bool {
        if shell.chat.wants_person() {
            self.window.set_minimized(false);
            self.window.focus_window();
        }
        if self.context.make_current().is_err() {
            eprintln!("graphics context lost; frame of the chat skipped");
            return false;
        }
        look::begin(&self.egui.egui_ctx);
        let mut close = false;
        self.egui.run(&self.window, |ui| {
            close |= ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::W));
            chat::alone(ui, shell, tabs);
        });
        self.context.prepare_for_rendering();
        self.egui.paint(&self.window);
        self.context.present();
        if std::mem::take(&mut self.again) || self.egui.egui_ctx.has_requested_repaint() {
            self.window.request_redraw();
        }
        close
    }
}

impl Drop for ChatWindow {
    fn drop(&mut self) {
        // Its textures are let go in whatever graphics are current.
        if self.context.make_current().is_ok() {
            self.egui.destroy();
        }
    }
}

/// At the right of the browser, or over its right edge where the screen ends.
fn beside(browser: &Window) -> Option<PhysicalPosition<i32>> {
    let (at, size) = (browser.outer_position().ok()?, browser.outer_size());
    let screen = browser.current_monitor()?;
    let width = SIZE.to_physical::<i32>(browser.scale_factor()).width;
    let last = screen.position().x + screen.size().width as i32 - width;
    Some(PhysicalPosition::new((at.x + size.width as i32).min(last), at.y))
}
