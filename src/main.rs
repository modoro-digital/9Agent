//! 9Agent: a browser whose tabs can be worked by AI agents you can watch.
//!
//! main.rs   start-up          app.rs   window, tabs, input
//! tab.rs    one page + one agent's cursor and current action
//! agent.rs  model loop        flow.rs  flow files       ui.rs  toolbar and agent panel
//! codex.rs  GPT through the Codex CLI
//! teach.rs  learning a flow from chat   chat.rs  the chat window and bubble
//! keychain.rs the saved API key (macOS)
//! motion.rs how the cursor moves and types
//! mcp.rs    lets agents outside 9Agent work its tabs
//!
//! Left out on purpose, for now: schedules, bookmarks, history, downloads, extensions.

mod agent;
mod app;
mod chat;
#[cfg(unix)]
mod codex;
mod flow;
#[cfg(target_os = "macos")]
mod keychain;
mod mcp;
mod motion;
mod tab;
mod teach;
mod ui;

use std::sync::{Arc, mpsc};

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
        allow: Allow,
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

/// Whether an agent's tab may load `url`. Websites can steer an agent, so it must not reach this computer
/// or the local network, except the sites in `allow` (for testing your own software).
///
/// Judged by the address as written: a public name that resolves to a private address is not caught.
pub fn agent_may_load(url: &Url, allow: &[Url]) -> bool {
    use std::net::IpAddr;
    let allowed = || allow.iter().any(|a| a.origin() == url.origin());
    let ip = match url.host() {
        // These stay inside the page. file: and anything else without a host does not.
        None => return matches!(url.scheme(), "about" | "data" | "blob"),
        Some(url::Host::Domain(name)) => {
            let name = name.trim_end_matches('.');
            let local = !name.contains('.') || [".localhost", ".local", ".internal"].iter().any(|s| name.ends_with(s));
            return !local || allowed();
        }
        Some(url::Host::Ipv4(ip)) => IpAddr::V4(ip),
        Some(url::Host::Ipv6(ip)) => IpAddr::V6(ip).to_canonical(),
    };
    let private = match ip {
        IpAddr::V4(ip) => {
            let shared = ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64;
            ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.octets()[0] == 0 || shared
        }
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unspecified() || ip.is_unique_local() || ip.is_unicast_link_local(),
    };
    !private || allowed()
}

const USAGE: &str = "usage: 9agent [--run FLOW.toml]\n       9agent mcp [--allow http://localhost:3000]...\n       both: [--home FOLDER] with flows/ and reports/";

/// Local sites an agent may open. See `agent_may_load`.
pub type Allow = Arc<[Url]>;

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
    let mut allow = vec![];
    let mut home = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match (arg.as_str(), &start) {
            ("--run", Start::Home) => {
                let path = args.next().ok_or("--run needs a flow file")?;
                start = Start::Flow(flow::parse(&std::fs::read_to_string(path)?)?);
            }
            ("mcp", Start::Home) => start = Start::Mcp,
            ("--allow", Start::Mcp) => allow.push(web_url(&args.next().ok_or("--allow needs an address")?)?),
            // Another agent starts us in its own folder, not where the flows are.
            ("--home", _) => {
                std::env::set_current_dir(args.next().ok_or("--home needs a folder")?)?;
                home = true;
            }
            _ => return Err(format!("unexpected option {arg}\n{USAGE}").into()),
        }
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let mut mcp_proxy = None;
    if matches!(start, Start::Mcp) {
        let (open, opened) = mpsc::channel();
        let (sender, receiver) = watch::channel(None);
        runtime.spawn(mcp::Server::new(open, receiver, allow.into(), home).run());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_cannot_reach_the_local_network() {
        let public = [Url::parse("https://example.com/").unwrap()];
        for url in [
            "http://localhost:3000/",
            "http://127.0.0.1/",
            "http://2130706433/",
            "http://192.168.1.1/",
            "http://10.0.0.5/",
            "http://169.254.169.254/latest/meta-data/",
            "http://100.64.0.1/",
            "http://0.0.0.0/",
            "http://[::1]/",
            "http://[::ffff:192.168.1.1]/",
            "http://[fd00::1]/",
            "http://printer.local/",
            "http://router/",
            "http://localhost./",
            "file:///etc/passwd",
        ] {
            assert!(!agent_may_load(&Url::parse(url).unwrap(), &public), "{url}");
        }
        assert!(agent_may_load(&Url::parse("https://www.google.com/").unwrap(), &public));
    }

    #[test]
    fn a_flow_may_test_the_local_site_it_starts_on_and_nothing_else_there() {
        let start = [Url::parse("http://localhost:3000/").unwrap()];
        assert!(agent_may_load(&Url::parse("http://localhost:3000/login").unwrap(), &start));
        assert!(!agent_may_load(&Url::parse("http://localhost:9200/").unwrap(), &start));
    }
}
