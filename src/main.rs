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

/// Whether an agent's tab may load `url`. Websites can steer an agent, so it must not reach this computer
/// or the local network, except the exact site its flow starts on (for testing your own software).
///
/// Judged by the address as written: a public name that resolves to a private address is not caught.
pub fn agent_may_load(url: &Url, start: &Url) -> bool {
    use std::net::IpAddr;
    let ip = match url.host() {
        // These stay inside the page. file: and anything else without a host does not.
        None => return matches!(url.scheme(), "about" | "data" | "blob"),
        Some(url::Host::Domain(name)) => {
            let name = name.trim_end_matches('.');
            let local = !name.contains('.') || [".localhost", ".local", ".internal"].iter().any(|s| name.ends_with(s));
            return !local || url.origin() == start.origin();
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
    !private || url.origin() == start.origin()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_cannot_reach_the_local_network() {
        let public = Url::parse("https://example.com/").unwrap();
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
        let start = Url::parse("http://localhost:3000/").unwrap();
        assert!(agent_may_load(&Url::parse("http://localhost:3000/login").unwrap(), &start));
        assert!(!agent_may_load(&Url::parse("http://localhost:9200/").unwrap(), &start));
    }
}
