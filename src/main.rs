//! 9Agent: a browser whose tabs can be worked by AI agents you can watch.
//!
//! main.rs   start-up          app.rs   window, tabs, input
//! tab.rs    one page + one agent's cursor and current action
//! agent.rs  model loop        flow.rs  flow files       ui.rs  toolbar and agent panel
//! codex.rs  GPT through the Codex CLI
//! teach.rs  learning a flow from chat   replay.rs repeating it without a model
//! chat.rs  the chat window and bubble
//! keychain.rs the saved API key (macOS)
//! motion.rs how the cursor moves and types
//! approvals.rs steps the person allowed ahead
//! limits.rs what an agent may reach and do   guard.rs checks every connection
//! mcp.rs    lets agents outside 9Agent work its tabs
//!
//! Left out on purpose, for now: schedules, bookmarks, history, downloads, extensions.

mod agent;
mod app;
mod approvals;
mod chat;
#[cfg(unix)]
mod codex;
mod flow;
mod guard;
#[cfg(target_os = "macos")]
mod keychain;
mod limits;
mod mcp;
mod motion;
mod replay;
mod tab;
mod teach;
mod ui;

use std::sync::mpsc;

use tokio::sync::{oneshot, watch};
use url::Url;
use winit::event_loop::{EventLoop, EventLoopProxy};

pub enum AppEvent {
    /// Servo has work for the window's thread.
    Wake,
    /// A page script answered: tab, request number, JSON or error.
    Script(u64, u64, Result<String, String>),
    /// Tab, run, message. Late messages of a run that has ended are dropped.
    Agent(u64, u64, agent::Msg),
    // From an agent outside 9Agent, over MCP.
    OpenTab {
        name: String,
        url: Url,
        limits: limits::Shared,
        reply: oneshot::Sender<Result<u64, String>>,
    },
    ListTabs(oneshot::Sender<String>),
    /// Answers with the agents' names once they have started.
    RunFlow(flow::Flow, oneshot::Sender<Result<String, String>>),
    FlowStatus(oneshot::Sender<String>),
    CloseTab {
        tab: u64,
        reply: oneshot::Sender<Result<String, String>>,
    },
    Step {
        tab: u64,
        action: agent::Action,
        reply: oneshot::Sender<Result<String, String>>,
    },
    Quit,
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

const USAGE: &str = "usage: 9agent [--run FLOW.toml]\n       9agent mcp [--allow http://localhost:3000]... [--site example.com]... [--read-only]\n       both: [--home FOLDER] with flows/ and reports/";

/// What the window opens with.
pub enum Start {
    Home,
    Flow(flow::Flow),
    /// Nothing: the agent outside opens the first tab.
    Mcp,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(unix)]
    if let [_, mode, socket] = &std::env::args().collect::<Vec<_>>()[..]
        && mode == "bridge"
    {
        return Ok(codex::bridge(socket)?);
    }
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .map_err(|_| "a TLS provider is already installed")?;
    let mut start = Start::Home;
    let mut limits = limits::Limits::default();
    let mut home = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match (arg.as_str(), &start) {
            ("--run", Start::Home) => {
                let path = args.next().ok_or("--run needs a flow file")?;
                let mut flow = flow::parse(&std::fs::read_to_string(&path)?)?;
                flow.approvals = approvals::load(std::path::Path::new(""), path.as_ref());
                flow.path = Some(path.into());
                start = Start::Flow(flow);
            }
            ("mcp", Start::Home) => start = Start::Mcp,
            ("--allow", Start::Mcp) => limits.local.push(web_url(&args.next().ok_or("--allow needs an address")?)?),
            ("--site", Start::Mcp) => limits.permissions.sites.push(args.next().ok_or("--site needs a site name")?),
            ("--read-only", Start::Mcp) => limits.permissions.access = limits::Access::Read,
            // Another agent starts us in its own folder, not where the flows are.
            ("--home", _) => {
                std::env::set_current_dir(args.next().ok_or("--home needs a folder")?)?;
                home = true;
            }
            _ => return Err(format!("unexpected option {arg}\n{USAGE}").into()),
        }
    }
    limits.permissions.check()?;
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let mut mcp_proxy = None;
    if matches!(start, Start::Mcp) {
        let (open, opened) = mpsc::channel();
        let (sender, receiver) = watch::channel(None);
        runtime.spawn(mcp::Server::new(open, receiver, limits.into(), home).run());
        // The window needs the main thread. Wait here for the first tab, or for the other agent to leave.
        if opened.recv().is_err() {
            return Ok(());
        }
        mcp_proxy = Some((sender, opened));
    }
    let event_loop = EventLoop::with_user_event().build()?;
    let mut app = app::App::new(event_loop.create_proxy(), runtime.handle().clone(), start);
    if let Some((sender, _)) = &mcp_proxy {
        sender.send_replace(Some(event_loop.create_proxy()));
    }
    event_loop.run_app(&mut app)?;
    // Time for agents to end the programs they started. No longer, because reading stdin cannot be interrupted.
    runtime.shutdown_timeout(std::time::Duration::from_millis(500));
    Ok(())
}
