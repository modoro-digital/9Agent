//! 9Agent: a browser whose tabs can be worked by AI agents you can watch.
//!
//! main.rs   start-up          app.rs   window, tabs, input
//! tab.rs    one page + one agent's cursor and current action
//! agent.rs  model loop        flow.rs  flow files       ui.rs  toolbar and agent panel
//!
//! Left out on purpose, for now: schedules, bookmarks, history, downloads, extensions.

mod agent;
mod app;
mod flow;
mod tab;
mod ui;

use url::Url;
use winit::event_loop::{EventLoop, EventLoopProxy};

pub enum AppEvent {
    /// Servo has work for the window's thread.
    Wake,
    /// A page script answered: tab, request number, JSON or error.
    Script(u64, u64, Result<String, String>),
    Agent(u64, agent::Msg),
}

#[derive(Clone)]
struct Waker(EventLoopProxy<AppEvent>);

impl servo::EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn servo::EventLoopWaker> {
        Box::new(self.clone())
    }
    fn wake(&self) {
        // Fails only after the window has closed.
        let _ = self.0.send_event(AppEvent::Wake);
    }
}

/// The only addresses an agent or a flow may open.
pub fn web_url(text: &str) -> Result<Url, String> {
    let url = Url::parse(text).map_err(|e| format!("{text}: {e}"))?;
    match url.scheme() {
        "http" | "https" => Ok(url),
        other => Err(format!("{other}: addresses are not allowed, only http and https")),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .map_err(|_| "a TLS provider is already installed")?;
    let mut run = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--run" => {
                run = Some(flow::parse(&std::fs::read_to_string(args.next().ok_or("--run needs a flow file")?)?)?)
            }
            _ => return Err(format!("unknown option {arg}\nusage: 9agent [--run flows/demo.toml]").into()),
        }
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let event_loop = EventLoop::with_user_event().build()?;
    let mut app = app::App::new(event_loop.create_proxy(), runtime.handle().clone(), run);
    event_loop.run_app(&mut app)?;
    Ok(())
}
