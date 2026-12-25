//! The one place pages are drawn. All tabs share it, because each separate one costs about 55 MB for the engine's
//! shaders, tiles and images. It holds one tab at a time; the others go on working without being drawn (see
//! `vendor/servo-paint`). The view of all tabs shows a small picture of each instead.
//! Left out: live video in that view. Its pictures take turns.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use egui_glow::glow::{self, HasContext as _};
use servo::{OffscreenRenderingContext, RenderingContext, WebView, WebViewId, WindowRenderingContext};
use winit::dpi::PhysicalSize;

use crate::look;

/// Between two small pictures.
pub const TURN: Duration = Duration::from_millis(100);

type Blit = Box<dyn Fn(&glow::Context, euclid::default::Rect<i32>) + Send + Sync>;

pub struct Screen {
    window: Rc<WindowRenderingContext>,
    page: Rc<OffscreenRenderingContext>,
    holds: Cell<Option<WebViewId>>,
    next_turn: Cell<Instant>,
    /// Copies the page into the window. Looked up while the window is painted, because the page may have got new memory
    /// after the frame was laid out, and the old memory is gone then.
    blit: Arc<Mutex<Option<Blit>>>,
}

impl Screen {
    pub fn new(window: Rc<WindowRenderingContext>, size: PhysicalSize<u32>) -> Self {
        let page = Rc::new(window.offscreen_context(size));
        Self { window, page, holds: Cell::default(), next_turn: Cell::new(Instant::now()), blit: Arc::default() }
    }

    /// For the engine.
    pub fn context(&self) -> Rc<OffscreenRenderingContext> {
        self.page.clone()
    }

    pub fn blit(&self) -> Arc<Mutex<Option<Blit>>> {
        self.blit.clone()
    }

    /// Call it before the window is painted.
    pub fn ready(&self) {
        *self.blit.lock().unwrap_or_else(PoisonError::into_inner) = self.page.render_to_parent_callback();
    }

    pub fn size(&self) -> PhysicalSize<u32> {
        self.page.size()
    }

    pub fn paint(&self, webview: &WebView) {
        self.clear();
        webview.paint();
        self.holds.set(Some(webview.id()));
    }

    /// A page that has nothing to show yet draws nothing, and new graphics memory holds whatever was there before.
    fn clear(&self) {
        self.page.prepare_for_rendering();
        let gl = self.window.glow_gl_api();
        let [r, g, b, _] = look::panel().to_normalized_gamma_f32();
        // SAFETY: plain calls on the window's own graphics, made current by the line above.
        unsafe {
            gl.disable(glow::SCISSOR_TEST);
            gl.clear_color(r, g, b, 1.);
            gl.clear(glow::COLOR_BUFFER_BIT);
        }
    }

    pub fn holds(&self, webview: &WebView) -> bool {
        self.holds.get() == Some(webview.id())
    }

    /// Whether the next small picture may be taken now.
    pub fn turn(&self) -> bool {
        let now = Instant::now();
        let yes = now >= self.next_turn.get();
        if yes {
            self.next_turn.set(now + TURN);
        }
        yes
    }

    /// Draws a page and keeps a picture of it, smaller by `cut`, in the memory of the old one.
    pub fn small(
        &self,
        webview: &WebView,
        cut: u32,
        old: Option<OffscreenRenderingContext>,
    ) -> OffscreenRenderingContext {
        self.paint(webview);
        let from = self.size();
        let to = PhysicalSize::new((from.width / cut).max(1), (from.height / cut).max(1));
        let small = old.filter(|old| old.size() == to).unwrap_or_else(|| self.window.offscreen_context(to));
        let gl = self.window.glow_gl_api();
        small.prepare_for_rendering();
        // SAFETY: plain calls on the window's own graphics, current since the page was drawn, with buffers that live
        // through this function.
        unsafe {
            let target = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            self.page.prepare_for_rendering();
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, target);
            gl.disable(glow::SCISSOR_TEST);
            let (w, h, tw, th) = (from.width as i32, from.height as i32, to.width as i32, to.height as i32);
            gl.blit_framebuffer(0, 0, w, h, 0, 0, tw, th, glow::COLOR_BUFFER_BIT, glow::LINEAR);
        }
        small
    }
}
