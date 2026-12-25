//! 9Flow: a browser whose tabs can be worked by AI agents you can watch.
//!
//! main.rs   start-up          app.rs   window, tabs, input
//! tab.rs    one page + one agent's cursor and current action
//! agent.rs  model loop        flow.rs  flow files       ui.rs  the panel beside the page
//! providers.rs whose models there are   chat_api.rs most of them   codex.rs GPT through the Codex CLI
//! codex_account.rs signing in to ChatGPT   settings_ui.rs choosing all that
//! teach.rs  learning a flow from chat   replay.rs repeating it without a model
//! bar.rs    tabs, toolbar, menus   home.rs a new tab   look.rs colors, font and icons   title_bar.rs window buttons (macOS)
//! chat.rs  the chat, in three places, and its bubble   chat_window.rs one of them   lang.rs the language of the window
//! keychain.rs the saved API keys and the key for sign-ins (macOS)
//! motion.rs how the cursor moves and types
//! approvals.rs steps the person allowed ahead
//! limits.rs what an agent may reach and do   guard.rs checks every connection
//! schedule.rs when flows run by themselves   history.rs how earlier runs went
//! profile.rs sign-ins, kept between starts   settings.rs the model to use
//! bots.rs   whose sign-ins and flows   bots_ui.rs their panel   bot_file.rs a bot in one file
//! vault.rs  encrypts sign-ins on disk (macOS)   seal.rs encrypts one file
//! background.rs working without a window   login.rs starting with the computer (macOS)
//! sends.rs  where reports go   send_ui.rs choosing that   composio.rs apps through Composio
//! share.rs  giving a flow away and taking one in   share_ui.rs its panel
//! beside.rs what the person set for a flow, outside its file   dialogs.rs choosing files (macOS)
//! mcp.rs    what agents outside 9Flow can do   door.rs where they come in   cli.rs the same from a terminal
//!
//! Left out on purpose, for now: bookmarks, history, downloads, extensions.

mod agent;
mod app;
mod approvals;
#[cfg(target_os = "macos")]
mod background;
mod bar;
mod beside;
mod blocklist;
mod bot_file;
mod bots;
mod bots_ui;
mod branch;
mod changes;
mod chat;
mod chat_api;
mod chat_window;
#[cfg(unix)]
mod cli;
#[cfg(unix)]
mod codex;
#[cfg(unix)]
mod codex_account;
mod composio;
#[cfg(target_os = "macos")]
mod dialogs;
#[cfg(unix)]
mod door;
mod editor;
mod editor_ui;
mod flow;
mod guard;
mod history;
mod history_ui;
mod home;
#[cfg(target_os = "macos")]
mod keychain;
mod lang;
mod limits;
#[cfg(target_os = "macos")]
mod login;
mod look;
mod mcp;
mod memory;
mod motion;
mod pace;
mod profile;
mod proof;
mod providers;
mod replay;
mod schedule;
mod screen;
mod seal;
mod send_ui;
mod sends;
mod settings;
mod settings_ui;
mod share;
mod share_ui;
#[cfg(target_os = "macos")]
mod shell_path;
mod tab;
mod teach;
#[cfg(target_os = "macos")]
mod title_bar;
mod ui;
#[cfg(target_os = "macos")]
mod vault;

use tokio::sync::oneshot;
use url::Url;
use winit::event_loop::{EventLoop, EventLoopProxy};

/// A flow, its file if it was saved before, and its tab's bot.
type Shown = (flow::Flow, Option<std::path::PathBuf>, String);

pub enum AppEvent {
    /// Servo has work for the window's thread.
    Wake,
    /// A page script answered: tab, request number, JSON or error.
    Script(u64, u64, Result<String, String>),
    /// Tab, run, message. Late messages of a run that has ended are dropped.
    Agent(u64, u64, agent::Msg),
    // From agents outside 9Flow, see `mcp.rs`.
    OpenTab {
        name: String,
        url: Url,
        /// The id of the bot whose sign-ins it uses.
        bot: String,
        limits: limits::Shared,
        reply: oneshot::Sender<Result<u64, String>>,
    },
    ListTabs(oneshot::Sender<Vec<mcp::OpenTab>>),
    /// Answers with its tabs once it has started.
    RunFlow {
        flow: Box<flow::Flow>,
        /// The id of the bot the agent may run it with.
        bot: String,
        by: String,
        reply: oneshot::Sender<Result<Vec<u64>, String>>,
    },
    /// How the runs in these tabs, or in all, are going.
    RunState {
        tabs: Option<Vec<u64>>,
        reply: oneshot::Sender<Vec<serde_json::Value>>,
    },
    Lesson {
        tab: u64,
        what: teach::Lesson,
        reply: oneshot::Sender<Result<String, String>>,
    },
    /// The flow shown in a tab.
    Taught {
        tab: u64,
        reply: oneshot::Sender<Result<Shown, String>>,
    },
    Ask(mcp::Question),
    /// The person lets every agent in from now on.
    AgentsAlways,
    /// The new list of ads and trackers, or why there is none.
    Blocklist(Result<std::collections::HashSet<String>, String>),
    /// Files beside or among the flows were written.
    FlowsChanged,
    CloseTab {
        tab: u64,
        reply: oneshot::Sender<Result<String, String>>,
    },
    Step {
        tab: u64,
        action: agent::Action,
        reply: oneshot::Sender<Result<String, String>>,
    },
    Composio(composio::News),
    Accounts(settings_ui::News),
    /// What came of sending a test.
    Tried(Result<String, String>),
    /// The person chose a file.
    Picked(ui::Cmd),
    /// From the menu bar.
    Show,
    StopFlows,
    /// The person opened 9Flow again, or came back to it.
    Activated,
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

const USAGE: &str =
    "usage: 9flow [--run FLOW.toml | --background] [--home FOLDER]\n       9flow help   for agents and scripts";

/// Where flows, reports and settings are if nobody says otherwise.
fn own_home() -> Result<std::path::PathBuf, String> {
    let user = std::env::home_dir().ok_or("there is no home folder; use --home")?;
    let place = if cfg!(target_os = "macos") { "Library/Application Support/9Flow" } else { "AppData/Roaming/9Flow" };
    let home = user.join(place);
    let flows = home.join("flows");
    if !flows.exists() {
        // Something to try at the first start.
        std::fs::create_dir_all(&flows)
            .and_then(|()| std::fs::write(flows.join("demo.toml"), include_str!("../flows/demo.toml")))
            .and_then(|()| std::fs::write(flows.join("books.toml"), include_str!("../flows/books.toml")))
            .map_err(|e| format!("{}: {e}", flows.display()))?;
    }
    Ok(home)
}

/// What the window opens with.
pub enum Start {
    Home,
    /// No window until it is needed.
    Background,
    Flow(Box<flow::Flow>),
}

/// The options every command for agents has, and the words that are left. Goes to the home folder.
#[cfg(unix)]
fn visitor(words: &[String]) -> Result<(door::Hello, Vec<String>), Box<dyn std::error::Error>> {
    let (mut hello, mut rest) = (door::Hello { wants: door::Wants::Mcp, ..Default::default() }, vec![]);
    let mut home = None;
    let mut words = words.iter().cloned();
    while let Some(word) = words.next() {
        let mut value = || words.next().ok_or(format!("{word} needs a value"));
        match word.as_str() {
            "--home" => home = Some(std::path::PathBuf::from(value()?)),
            "--who" => hello.who = value()?,
            "--allow" => hello.local.push(web_url(&value()?)?),
            "--site" => hello.permissions.sites.push(value()?),
            "--read-only" => hello.permissions.access = limits::Access::Read,
            _ => rest.push(word),
        }
    }
    hello.permissions.check()?;
    // Another agent starts us in its own folder, not where the flows are.
    std::env::set_current_dir(home.map_or_else(own_home, Ok)?)?;
    Ok((hello, rest))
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
    let words: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(unix)]
    if let Some((command, words)) = words.split_first().filter(|(w, _)| *w == "mcp" || cli::is_command(w)) {
        let (hello, words) = visitor(words)?;
        if command == "mcp" {
            if let Some(word) = words.first() {
                return Err(format!("unexpected {word}").into());
            }
            door::mcp(&hello)?;
            return Ok(());
        }
        std::process::exit(cli::run(command, &words, hello));
    }
    let mut start = Start::Home;
    let mut home = false;
    let mut run = None;
    let mut args = words.into_iter();
    while let Some(arg) = args.next() {
        match (arg.as_str(), &start) {
            // Absolute, because the home folder changes what it means.
            ("--run", Start::Home) if run.is_none() => {
                run = Some(std::path::absolute(args.next().ok_or("--run needs a flow file")?)?);
            }
            ("--background", Start::Home) if run.is_none() => start = Start::Background,
            ("--home", _) => {
                std::env::set_current_dir(args.next().ok_or("--home needs a folder")?)?;
                home = true;
            }
            _ => return Err(format!("unexpected option {arg}\n{USAGE}").into()),
        }
    }
    if !home {
        std::env::set_current_dir(own_home()?)?;
    }
    if let Some(path) = run {
        // Only now, so that approvals come from the home folder and never from the folder 9Flow was started in.
        start = Start::Flow(flow::load(&path)?.into());
    }
    #[cfg(unix)]
    if matches!(start, Start::Home) && door::show_running() {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    shell_path::fix();
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let mut event_loop = EventLoop::with_user_event();
    #[cfg(target_os = "macos")]
    if matches!(start, Start::Background) {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        event_loop.with_activation_policy(ActivationPolicy::Accessory).with_activate_ignoring_other_apps(false);
    }
    let event_loop = event_loop.build()?;
    let mut app = app::App::new(event_loop.create_proxy(), runtime.handle().clone(), start);
    event_loop.run_app(&mut app)?;
    // Time for agents to end the programs they started. No longer, because reading stdin cannot be interrupted.
    runtime.shutdown_timeout(std::time::Duration::from_millis(500));
    Ok(())
}
