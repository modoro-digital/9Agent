//! The window: owns Servo and the tabs, and routes input, drawing and agent requests.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use chrono::Local;
use egui_glow::EguiGlow;
use euclid::Scale;
use serde_json::{Value, json};
use servo::{
    ClipboardAction, CompositionEvent, CompositionState, CreateNewWebViewRequest, DevicePoint, ImeEvent, InputEvent,
    Key, LoadStatus, Modifiers, MouseButton, MouseButtonAction, MouseButtonEvent, MouseMoveEvent, NamedKey,
    NavigationRequest, Preferences, RenderingContext, Servo, ServoBuilder, WebResourceLoad, WebResourceResponse,
    WebView, WebViewBuilder, WebViewDelegate, WebViewId, WheelDelta, WheelEvent, WheelMode, WindowRenderingContext,
};
use tokio::runtime::Handle;
use url::Url;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::{ElementState, Ime, KeyEvent, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::keyboard::{Key as WinitKey, NamedKey as WinitNamed};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::{UserAttentionType, Window, WindowId};

use crate::agent::{self, Action, Brain, End, Job, Kit, Msg};
use crate::approvals;
#[cfg(target_os = "macos")]
use crate::background::Background;
use crate::bar;
use crate::blocklist::{self, Blocklist};
use crate::bot_file;
use crate::bots::{self, Seat};
use crate::bots_ui;
use crate::branch;
use crate::changes;
use crate::chat_window::ChatWindow;
use crate::codex_account;
use crate::composio;
use crate::editor::{self, Editor};
use crate::flow::{self, Flow};
use crate::guard;
use crate::history;
use crate::lang;
use crate::limits::{self, Limits};
use crate::look;
use crate::memory;
use crate::pace::Pace;
use crate::profile::{self, Profile};
use crate::proof::{self, Proof};
use crate::providers::{self, Provider};
use crate::replay;
use crate::schedule;
use crate::screen::{self, Screen};
use crate::send_ui;
use crate::sends;
use crate::settings::{self, ChatMode};
use crate::settings_ui;
use crate::share;
use crate::share_ui;
use crate::tab::{self, AgentInfo, State, Tab, press_key};
use crate::teach::{self, Lesson, Teach};
use crate::ui::{self, Cmd, Shell};
use crate::{AppEvent, Start, Waker};

/// Drawn by 9Flow itself, see `home.rs`.
const HOME: &str = "about:blank";
/// Each tab holds a page and its picture in memory.
const TABS_MAX: usize = 12;
pub const NO_TAB: &str = "You have no tab with that number. It may have been closed.";
/// The name under which scheduled runs are written down.
const SCHEDULE: &str = "schedule";
/// And under which those the person started are.
const YOU: &str = "you";
const LIST_CHECK: Duration = Duration::from_secs(3600);
const DUE_CHECK: Duration = Duration::from_secs(5);
const FRAME: Duration = Duration::from_millis(16);

/// What pages report between frames. Servo calls this on the window's thread.
#[derive(Default)]
struct Inbox {
    repaint: RefCell<Vec<WebView>>,
    /// With the limits of the agent whose tab asked, if any.
    popups: RefCell<Vec<(WebViewId, CreateNewWebViewRequest, Option<limits::Shared>)>>,
    crashed: RefCell<Vec<WebView>>,
    /// Those with a new picture for their tab, or none any more.
    icons: RefCell<Vec<WebView>>,
    /// Tabs worked by agents, with the limits of each.
    agents: RefCell<HashMap<WebViewId, limits::Shared>>,
    opened: guard::Opened,
    blocklist: Blocklist,
    /// See `memory.rs`.
    tidy: Tidy,
}

struct Tidy(Sender<()>);

impl Default for Tidy {
    fn default() -> Self {
        Self(memory::start())
    }
}

impl Tidy {
    fn soon(&self) {
        // Its thread ends only with this.
        let _ = self.0.send(());
    }
}

impl WebViewDelegate for Inbox {
    fn notify_load_status_changed(&self, _webview: WebView, status: LoadStatus) {
        if status == LoadStatus::Complete {
            self.tidy.soon();
        }
    }
    fn notify_favicon_changed(&self, webview: WebView) {
        self.icons.borrow_mut().push(webview);
    }
    fn notify_new_frame_ready(&self, webview: WebView) {
        self.repaint.borrow_mut().push(webview);
    }
    fn request_create_new(&self, parent: WebView, request: CreateNewWebViewRequest) {
        let limits = self.agents.borrow().get(&parent.id()).cloned();
        self.popups.borrow_mut().push((parent.id(), request, limits));
    }
    /// No website may send a tab to a local file or another program.
    fn request_navigation(&self, _webview: WebView, request: NavigationRequest) {
        if matches!(request.url.scheme(), "http" | "https" | "about" | "data" | "blob") {
            request.allow();
        } else {
            eprintln!("blocked a page from opening a {}: address", request.url.scheme());
            request.deny();
        }
    }
    /// Servo asks here for every load, so this also covers links, frames and page scripts. It does not
    /// ask again after a redirect; `Tab::script_done` keeps the agent from reading where that led.
    fn load_web_resource(&self, webview: WebView, load: WebResourceLoad) {
        let url = load.request().url.clone().into_url();
        let limits = self.agents.borrow().get(&webview.id()).cloned();
        let page = load.request().is_for_main_frame;
        // In the person's own tab, a private place may use others. What a page from the internet asks for is not the
        // person's choice; the address bar is, see `Cmd::Go`.
        // By the referrer, because the tab's address is still the old one while a page starts to load. A page can leave
        // it out, and is then taken for one from the internet, but cannot name another site.
        let from = load.request().referrer_url.clone().map(|u| u.into_url());
        let from_private = || from.as_ref().is_some_and(|u| self.opened.is_private_site(u));
        let (refused, may_be_private) = match limits {
            Some(l) if page => (l.may_visit(&url).is_err(), l.may_be_private(&url)),
            Some(l) => (!l.may_load(&url), l.may_be_private(&url)),
            None if from_private() => (false, true),
            None => (!page && !Limits::default().may_load(&url), false),
        };
        if !page && !refused && self.blocklist.blocks(&url, from.as_ref().or(webview.url().as_ref())) {
            // Empty and not an error, so that the page does not try again.
            return load.intercept(WebResourceResponse::new(url)).finish();
        }
        if !refused {
            if may_be_private {
                self.opened.add_new(&url);
            }
        } else {
            eprintln!("blocked a page from loading {url}");
            let mut answer = load.intercept(WebResourceResponse::new(url));
            answer.send_body_data(b"<p>9Flow blocked this address: a page or an agent may not open it.".to_vec());
            answer.finish();
        }
    }
    fn notify_crashed(&self, webview: WebView, reason: String, _backtrace: Option<String>) {
        eprintln!("page crashed: {reason}");
        self.crashed.borrow_mut().push(webview);
    }
}

struct Browser {
    /// The id of the bot in whose tab the person last taught.
    lesson_bot: String,
    /// The flows agents outside are showing, by tab.
    lessons: BTreeMap<u64, Teach>,
    // Dropped in this order: pages before the engine, the engine before its window.
    tabs: Vec<Tab>,
    /// While the person has the chat in a window of its own.
    chat: Option<ChatWindow>,
    egui: EguiGlow,
    servo: Servo,
    context: Rc<WindowRenderingContext>,
    window: Window,
    inbox: Rc<Inbox>,
    shell: Shell,
    next_id: u64,
    /// The day old runs were last deleted.
    forgot: Option<chrono::NaiveDate>,
    /// Runs started so far.
    runs: u64,
    pace: Rc<Pace>,
    list_check: Instant,
    screen: Rc<Screen>,
    page_size: PhysicalSize<u32>,
    /// The active page, in points; `None` while the grid shows.
    page: Option<egui::Rect>,
    /// Keys go to the page instead of the toolbar.
    page_focused: bool,
    mouse: DevicePoint,
    /// When the person last took hold of the window by its strip of tabs.
    gripped: Option<Instant>,
    modifiers: Modifiers,
    shots: Option<Shots>,
    /// Since when there is no window to see.
    hidden_since: Option<Instant>,
    drawn: Instant,
    /// Only in the person's own 9Flow.
    #[cfg(target_os = "macos")]
    background: Option<Background>,
    /// When to look for scheduled flows again.
    due_check: Instant,
    /// Let go only after Servo has written to it.
    profile: Option<Profile>,
}

/// Test aid: writes the window to a folder once a second.
struct Shots {
    dir: String,
    count: u32,
    next: Instant,
}

pub struct App {
    proxy: EventLoopProxy<AppEvent>,
    runtime: Handle,
    start: Start,
    browser: Option<Browser>,
}

impl App {
    pub fn new(proxy: EventLoopProxy<AppEvent>, runtime: Handle, start: Start) -> Self {
        Self { proxy, runtime, start, browser: None }
    }
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.browser.is_some() {
            return;
        }
        let mut browser = Browser::open(event_loop, &self.proxy, &self.runtime, &self.start);
        match std::mem::replace(&mut self.start, Start::Home) {
            Start::Flow(flow) => browser.run_flow_from_window(*flow, &self.runtime, &self.proxy),
            Start::Background => {}
            Start::Home => browser.open_home(),
        }
        browser.forget_runs();
        self.browser = Some(browser);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        let Some(b) = &mut self.browser else { return };
        let waiting = b.tabs.iter().filter(|t| t.waits_for_person()).count();
        // Pages do that all the time, and the chat shows nothing of them.
        let waking = matches!(event, AppEvent::Wake);
        match event {
            AppEvent::Wake => b.pump(),
            AppEvent::Script(id, no, result) => {
                if let Some(tab) = b.tab(id) {
                    tab.script_done(no, result);
                }
            }
            AppEvent::Quit => event_loop.exit(),
            AppEvent::Composio(news) => b.shell.send.news(news),
            AppEvent::Accounts(news) => {
                let look = matches!(news, settings_ui::News::SignedIn(Ok(())));
                b.shell.accounts.news(news);
                if look {
                    b.accounts(settings_ui::Cmd::Look, &self.runtime, &self.proxy);
                }
            }
            AppEvent::Picked(cmd) => b.command(cmd, &self.runtime, &self.proxy),
            AppEvent::Tried(result) => b.shell.send.note = Some(result),
            AppEvent::Show => b.show(true),
            // A start in the background also counts as coming to the front.
            AppEvent::Activated if b.hidden_since.is_some_and(|t| t.elapsed() > Duration::from_secs(3)) => b.show(true),
            AppEvent::Activated => {}
            AppEvent::StopFlows => b.stop_flows(),
            AppEvent::OpenTab { name, url, bot, limits, reply } => {
                let full = || format!("{TABS_MAX} tabs are open already. Close one first.");
                let seat = if b.tabs.len() >= TABS_MAX { Err(full()) } else { b.seat(&bot) };
                let result = seat.map(|seat| {
                    let id = b.open_agent_tab(seat, name, url, limits);
                    if let Some(tab) = b.tab(id) {
                        // In case it shows a flow here.
                        tab.recorded = Some(vec![]);
                    }
                    b.shell.grid = b.tabs.len() > 1;
                    b.show_agents();
                    id
                });
                let _ = reply.send(result);
            }
            AppEvent::RunFlow { flow, bot, by, reply } => {
                // The person may have given it to another bot since the agent was allowed.
                let same = |all: bots::Bots| flow.path.as_ref().is_some_and(|p| all.of(p).id == bot);
                let result = match bots::load(Path::new("")).map(same) {
                    Ok(true) => b.run_flow(*flow, &by, &self.runtime, &self.proxy),
                    Ok(false) => Err("The person gave this flow to another bot in the meantime. Try again.".into()),
                    Err(e) => Err(e),
                };
                let _ = reply.send(result);
                b.show_agents();
            }
            AppEvent::RunState { tabs, reply } => drop(reply.send(b.run_state(tabs))),
            AppEvent::Lesson { tab, what, reply } => drop(reply.send(b.lesson(tab, what))),
            AppEvent::Taught { tab, reply } => {
                b.collect_lesson(tab);
                let lesson = b.lessons.get(&tab).filter(|l| !l.steps.is_empty());
                let taught = lesson.ok_or("No steps were shown in this tab. Call begin_step first.".to_owned());
                let bot = b.tabs.iter().find(|t| t.id == tab).map(|t| t.bot.clone()).unwrap_or(bots::MAIN.into());
                let _ = reply.send(taught.and_then(|l| Ok((l.flow()?, l.file(), bot))));
            }
            AppEvent::Ask(question) => {
                b.shell.questions.push(question);
                b.show(false);
                b.window.request_user_attention(Some(UserAttentionType::Informational));
                if !b.window.has_focus() {
                    notify("An agent asks for your permission in 9Flow.");
                }
            }
            AppEvent::AgentsAlways => {
                let mut settings = b.shell.settings.clone();
                settings.agents_always = true;
                b.command(Cmd::SaveSettingsOfApp(settings), &self.runtime, &self.proxy);
            }
            AppEvent::FlowsChanged => b.reload(),
            AppEvent::Blocklist(Ok(hosts)) => b.inbox.blocklist.set(hosts),
            // An old list still does its work, and the next try comes by itself.
            AppEvent::Blocklist(Err(e)) => {
                eprintln!("no new list of ads and trackers: {e}");
                if b.inbox.blocklist.is_empty() {
                    b.shell.notice = Some(format!("Ads are not blocked yet: {e}. 9Flow tries again in an hour."));
                }
            }
            AppEvent::ListTabs(reply) => {
                let tabs = b.tabs.iter().filter_map(|t| {
                    let agent = t.agent.as_ref().filter(|a| a.task.is_none())?;
                    let url = t.webview.url().map(|u| u.to_string()).unwrap_or_default();
                    let line = format!("Tab {} ({}): {url}", t.id, agent.name);
                    Some(crate::mcp::OpenTab { id: t.id, bot: t.bot.clone(), line })
                });
                let _ = reply.send(tabs.collect());
            }
            AppEvent::CloseTab { tab, reply } => {
                let result = if b.outside_tab(tab).is_some() {
                    b.close(tab);
                    b.lessons.remove(&tab);
                    Ok("Closed".into())
                } else {
                    Err(NO_TAB.into())
                };
                let _ = reply.send(result);
            }
            AppEvent::Step { tab, action, reply } => match b.outside_tab(tab) {
                Some(tab) => tab.start(action, reply, &self.proxy),
                None => drop(reply.send(Err(NO_TAB.into()))),
            },
            AppEvent::Agent(id, run, msg) => {
                let live = |t: &Tab| t.agent.as_ref().is_some_and(|a| a.run == run && !a.state.is_over());
                // Dropping the message also drops its reply, which ends the late agent's step.
                if !b.tab(id).is_some_and(|t| live(t)) {
                    return;
                }
                b.collect_recorded();
                let teaching = b.shell.teach.tab == Some(id);
                let lost = teaching && !b.shell.teach.in_step();
                let Some(tab) = b.tab(id) else { return };
                match msg {
                    Msg::Act { action, reply } if lost && !matches!(action, Action::Read { .. } | Action::Ask(_)) => {
                        let _ = reply.send(Err("Call begin_step first, so this is saved with a step.".into()));
                    }
                    Msg::Act { action, reply } => tab.start(action, reply, &self.proxy),
                    Msg::Teach { change, reply } if teaching => {
                        let _ = reply.send(b.shell.teach.change(change));
                    }
                    // Dropping the reply tells the agent the lesson is over.
                    Msg::Teach { .. } => {}
                    Msg::Recorded { take, reply } => {
                        let recorded = tab.recorded.clone().unwrap_or_default();
                        if take {
                            tab.take_recorded();
                        }
                        let _ = reply.send(recorded);
                    }
                    Msg::Learned { at, step } => {
                        let file = tab.agent.as_ref().and_then(|a| a.flow_file.clone());
                        let saved = file.ok_or("this flow is not saved".to_owned());
                        tab.log(match saved.and_then(|f| flow::save_learned(&f, at, &step)) {
                            Ok(()) => format!("Remembered \"{}\" for next time", step.name),
                            Err(e) => format!("\"{}\" was not remembered: {e}", step.name),
                        });
                        b.reload();
                    }
                    Msg::Picture { file, reply } => tab.picture(file, reply),
                    Msg::Step(step) => {
                        let whole = tab.agent.as_ref().and_then(|a| a.lane_of).unwrap_or(id);
                        if let Some(agent) = b.tab(whole).and_then(|t| t.agent.as_mut()) {
                            agent.steps.push(step);
                        }
                    }
                    Msg::Lane { name, url, reply } => drop(reply.send(b.open_lane(id, name, url))),
                    Msg::Used(used) => {
                        // What a flow costs is written down with the tab that began it.
                        let whole = tab.agent.as_ref().and_then(|a| a.lane_of);
                        for id in [Some(id), whole].into_iter().flatten() {
                            if let Some(agent) = b.tab(id).and_then(|t| t.agent.as_mut()) {
                                agent.used += used;
                            }
                        }
                    }
                    Msg::Note(line) => tab.log(line),
                    Msg::Proof(path) => {
                        tab.log(format!("Saved {}", path.display()));
                        if let Some(agent) = &mut tab.agent {
                            agent.proof = Some(path);
                        }
                    }
                    Msg::Finished(Ok(End::Reply(text))) => b.end_lesson(Ok(text)),
                    Msg::Finished(Ok(End::Report(path))) => b.end_run(id, State::Done(Some(path))),
                    Msg::Finished(Ok(End::Nothing)) => b.end_run(id, State::Done(None)),
                    Msg::Finished(Err(e)) => b.end_run(id, State::Failed(e)),
                }
            }
        }
        if b.tabs.iter().filter(|t| t.waits_for_person()).count() > waiting {
            // The person is often in another program while agents work.
            let needy =
                b.tabs.iter().find(|t| t.waits_for_person() && t.agent.as_ref().is_some_and(|a| a.by == SCHEDULE));
            if let Some(id) = needy.map(|t| t.id) {
                b.show_problem(id);
            }
            b.window.request_user_attention(Some(UserAttentionType::Critical));
            if !b.window.has_focus() {
                notify(&b.needs_you());
            }
        }
        if waking {
            b.window.request_redraw();
        } else {
            b.redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(b) = &mut self.browser else { return };
        for tab in &mut b.tabs {
            tab.tick(&self.proxy);
        }
        b.watch_lesson();
        b.place_chat(event_loop);
        b.end_lanes();
        b.run_due(&self.runtime, &self.proxy);
        b.keep_going();
        let now = Instant::now();
        let busy = b.tabs.iter().any(Tab::animating);
        if busy {
            b.window.request_redraw();
        }
        let all = b.all_tabs_show() && !b.tabs.is_empty();
        if all && now >= b.drawn + screen::TURN {
            b.window.request_redraw();
        }
        event_loop.set_control_flow(match (&b.shots, busy) {
            (_, true) => ControlFlow::WaitUntil(now + FRAME),
            (None, _) if all => ControlFlow::WaitUntil(now + screen::TURN),
            (Some(shots), _) => {
                if now >= shots.next {
                    b.window.request_redraw();
                }
                ControlFlow::WaitUntil(shots.next.max(now + FRAME))
            }
            // Short, because this clock stands still while the computer sleeps.
            _ if !b.shell.schedules.is_empty() => ControlFlow::WaitUntil(now + DUE_CHECK),
            _ => ControlFlow::Wait,
        });
    }

    /// Servo writes the sign-ins when it is dropped, and macOS ends the program right after this.
    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(b) = &mut self.browser {
            b.chat = None;
            let _ = b.context.make_current();
        }
        self.browser = None;
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, window: WindowId, event: WindowEvent) {
        let Some(b) = &mut self.browser else { return };
        if window != b.window.id() {
            // Another one is the chat's, or was a moment ago.
            if b.chat.as_ref().is_some_and(|c| c.is(window)) {
                b.chat_event(event, &self.runtime, &self.proxy);
            }
            return;
        }
        match event {
            // Schedules only run while 9Flow does. It goes on in the menu bar, where Quit ends it.
            #[cfg(target_os = "macos")]
            WindowEvent::CloseRequested if b.shell.schedules.values().any(|s| !s.paused) => {
                b.hide();
            }
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::DroppedFile(path) if path.extension().is_some_and(|e| e == share::EXTENSION) => {
                b.share(share_ui::Cmd::Import(path), &self.proxy);
            }
            WindowEvent::DroppedFile(path) if path.extension().is_some_and(|e| e == bot_file::EXTENSION) => {
                b.shell.bot_form.open(path);
                b.shell.side = Some(ui::Side::Bot);
                b.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                b.draw();
                b.obey(&self.runtime, &self.proxy);
            }
            WindowEvent::Resized(size) if size.width > 0 && size.height > 0 => {
                b.context.resize(size);
                b.window.request_redraw();
            }
            event => {
                b.input(event);
                b.window.request_redraw();
            }
        }
        b.pump();
    }
}

/// Gets the key for the sign-ins of all bots and has everything encrypted from here on.
#[cfg(target_os = "macos")]
fn unlock(main: &Path, home: &Path) -> Result<usize, String> {
    let key = crate::keychain::sign_ins_key().map_err(|e| {
        format!(
            "Your sign-ins are locked, because macOS did not hand over their key ({e}). Quit 9Flow, open it again and choose \
             Always Allow when macOS asks."
        )
    })?;
    let mut folders = vec![main.to_owned()];
    folders.extend(Some(home.join("bots")).filter(|bots| bots.is_dir()));
    crate::vault::start(key, &folders).map_err(|e| format!("Your sign-ins could not be opened. {e}."))
}

impl Browser {
    fn open(event_loop: &ActiveEventLoop, proxy: &EventLoopProxy<AppEvent>, runtime: &Handle, start: &Start) -> Self {
        let hidden = matches!(start, Start::Background);
        let attributes = Window::default_attributes()
            .with_title("9Flow")
            .with_inner_size(LogicalSize::new(1440., 900.))
            .with_min_inner_size(LogicalSize::new(760., 480.))
            .with_visible(!hidden);
        // The tabs take the place of the title.
        #[cfg(target_os = "macos")]
        let attributes = {
            use winit::platform::macos::WindowAttributesExtMacOS;
            attributes.with_titlebar_transparent(true).with_title_hidden(true).with_fullsize_content_view(true)
        };
        let window = event_loop.create_window(attributes).expect("could not open a window");
        window.set_ime_allowed(true);
        let context = Rc::new(
            WindowRenderingContext::new(
                event_loop.display_handle().expect("no display"),
                window.window_handle().expect("no window handle"),
                window.inner_size(),
            )
            .expect("could not start graphics"),
        );
        context.make_current().expect("could not use graphics");
        let egui = EguiGlow::new(event_loop, context.glow_gl_api(), None, None, false);
        look::start(&egui.egui_ctx);
        let inbox = Rc::<Inbox>::default();
        let mut preferences = Preferences::default();
        // A proxy from the environment may be the only way out, for example at work. It stays in charge then.
        let own_proxy = [&preferences.network_http_proxy_uri, &preferences.network_https_proxy_uri];
        let notice = if own_proxy.iter().any(|p| !p.is_empty()) {
            Some("You use a network proxy, so 9Flow cannot check where redirects and site names lead.".into())
        } else {
            let address = guard::start(runtime, inbox.opened.clone()).expect("could not start the network guard");
            preferences.network_http_proxy_uri = address.clone();
            preferences.network_https_proxy_uri = address;
            // NO_PROXY from the environment would lead around the guard.
            preferences.network_http_no_proxy.clear();
            None
        };
        let waker = Box::new(Waker(proxy.clone()));
        let home = Path::new("");
        let mut problems: Vec<String> = notice.into_iter().collect();
        let mut take = |problem: String| problems.push(problem);
        let mut failed = false;
        let mut profile = profile::open(home).unwrap_or_else(|e| {
            take(format!("Sign-ins are not kept: {e}"));
            failed = true;
            None
        });
        #[cfg(target_os = "macos")]
        if let Some(open) = &profile {
            match unlock(&open.dir, home) {
                Ok(0) => {}
                Ok(n) => take(format!(
                    "{n} files with sign-ins came from another computer or an older key and cannot be read. Sign in again."
                )),
                Err(e) => {
                    take(e);
                    failed = true;
                }
            }
        }
        // Without the key, Servo would begin with nothing and write that over the sign-ins when it ends.
        if failed {
            profile = None;
        }
        // The other window has both: each schedule must start one run, not two.
        let schedules = match &profile {
            Some(_) => schedule::load(home).unwrap_or_else(|e| {
                take(format!("No flow runs by itself: {e}"));
                Default::default()
            }),
            None => {
                let other = "Another 9Flow window is open. Sign-ins and schedules work only there.";
                take(if failed { "No flow runs by itself until then.".into() } else { other.into() });
                Default::default()
            }
        };
        let mut settings = settings::load(home).unwrap_or_else(|e| {
            take(e);
            Default::default()
        });
        lang::choose(settings.language.as_deref());
        // Codex needs no key, so it is the better start for someone who has not set one.
        let codex = std::env::var_os("ANTHROPIC_API_KEY").is_none() && on_path("codex");
        let provider = settings.provider.unwrap_or(if codex { Provider::Codex } else { Provider::Claude });
        settings.provider = Some(provider);
        #[cfg(target_os = "macos")]
        let background = Background::start(proxy).map(Some).unwrap_or_else(|e| {
            take(format!("No icon in the menu bar: {e}"));
            None
        });
        #[cfg(target_os = "macos")]
        if let Err(e) = crate::login::refresh() {
            take(format!("9Flow may not start at login: {e}"));
        }
        #[cfg(unix)]
        if profile.is_some() {
            let door = crate::door::listen(proxy.clone());
            runtime.spawn(async move {
                if let Err(e) = door.await {
                    eprintln!("Agents outside 9Flow cannot come in: {e}");
                }
            });
        }
        let opts = servo::Opts { config_dir: profile.as_ref().map(|p| p.dir.clone()), ..Default::default() };
        let servo = ServoBuilder::default().opts(opts).preferences(preferences).event_loop_waker(waker).build();
        let shell = Shell {
            side: None,
            detail: None,
            grip: Default::default(),
            window_buttons: false,
            home_text: String::new(),
            location: String::new(),
            editing: false,
            focus_location: false,
            grid: false,
            history: None,
            active: 0,
            preferences: None,
            accounts: Default::default(),
            settings,
            #[cfg(target_os = "macos")]
            at_login: crate::login::is_on(),
            schedules,
            runs: history::load(home),
            flows: flow::load_dir(Path::new("flows")),
            bots: bots::load(Path::new("")),
            bot: bots::MAIN.into(),
            bot_form: Default::default(),
            notice: (!problems.is_empty()).then(|| problems.join(" ")),
            send: Default::default(),
            desk: Default::default(),
            editor: None,
            editing_flow: false,
            questions: vec![],
            teach: Default::default(),
            chat: Default::default(),
            cmds: vec![],
        };
        let shots = std::env::var("NINEFLOW_SHOTS").ok().map(|dir| Shots { dir, count: 0, next: Instant::now() });
        let pace = Rc::new(Pace::default());
        pace.gap.set(Duration::from_secs(shell.settings.page_gap().into()));
        let mut browser = Self {
            tabs: vec![],
            egui,
            servo,
            context: context.clone(),
            inbox,
            shell,
            next_id: 1,
            forgot: None,
            runs: 0,
            pace,
            list_check: Instant::now(),
            due_check: Instant::now(),
            lesson_bot: bots::MAIN.into(),
            lessons: Default::default(),
            chat: None,
            hidden_since: hidden.then(Instant::now),
            drawn: Instant::now(),
            #[cfg(target_os = "macos")]
            background,
            screen: Rc::new(Screen::new(context.clone(), window.inner_size())),
            page_size: window.inner_size(),
            window,
            page: None,
            page_focused: false,
            mouse: DevicePoint::zero(),
            gripped: None,
            modifiers: Modifiers::empty(),
            shots,
            profile,
        };
        // Otherwise nobody would know why no flow runs.
        if failed && hidden {
            browser.show(false);
        }
        browser
    }

    fn tab(&mut self, id: u64) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    fn active(&self) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == self.shell.active)
    }

    /// Lets Servo work, then collects what its pages reported. The lists are taken before their loops:
    /// Servo may report again during one.
    fn pump(&mut self) {
        self.servo.spin_event_loop();
        let popups = self.inbox.popups.take();
        for (parent, request, limits) in popups {
            // Its tab has just been closed. Nobody can tell whose sign-ins the popup should have.
            let Some(bot) = self.tabs.iter().find(|t| t.webview.id() == parent).map(|t| t.bot.clone()) else {
                continue;
            };
            let Ok(seat) = self.seat(&bot) else { continue };
            let id = self.add_tab(seat, |ctx| request.builder(ctx));
            // A popup keeps the limits of the agent's tab it came from.
            if let (Some(limits), Some(tab)) = (limits, self.tab(id)) {
                let webview = tab.webview.id();
                self.inbox.agents.borrow_mut().insert(webview, limits);
            }
        }
        let crashed = self.inbox.crashed.take();
        for webview in crashed {
            if let Some(id) = self.tabs.iter().find(|t| t.webview == webview).map(|t| t.id) {
                self.end_run(id, State::Failed("The page crashed. Reload it, then run the flow again.".into()));
            }
        }
        for webview in self.inbox.icons.take() {
            let icon = webview.favicon().and_then(|image| icon(&self.egui.egui_ctx, &image));
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.webview == webview) {
                tab.icon = icon;
                self.window.request_redraw();
            }
        }
        if !self.inbox.repaint.borrow().is_empty() {
            self.window.request_redraw();
        }
    }

    fn seat(&self, bot: &str) -> Result<Seat, String> {
        if bot != bots::MAIN && self.profile.is_none() {
            return Err("Your bots are not open in this 9Flow. The note at the top says why.".into());
        }
        self.shell.bots.as_ref().map_err(Clone::clone)?.get(bot).ok_or("This bot is gone.")?;
        bots::seat(Path::new(""), bot)
    }

    /// The person's start page, with the bot they look at.
    fn open_home(&mut self) {
        let main = Seat { bot: bots::MAIN.into(), folder: None };
        let seat = self.seat(&self.shell.bot).unwrap_or(main);
        let id = self.open_tab(seat, Url::parse(HOME).expect("HOME is a valid address"));
        if let Some(tab) = self.tab(id) {
            tab.home = true;
        }
    }

    fn open_tab(&mut self, seat: Seat, url: Url) -> u64 {
        let servo = self.servo.clone();
        self.add_tab(seat, |ctx| WebViewBuilder::new(&servo, ctx).url(url))
    }

    fn add_tab(&mut self, seat: Seat, builder: impl FnOnce(Rc<dyn RenderingContext>) -> WebViewBuilder) -> u64 {
        let webview = builder(self.screen.context())
            .delegate(self.inbox.clone())
            .profile(seat.folder)
            .hidpi_scale_factor(Scale::new(self.window.scale_factor() as f32))
            .build();
        webview.show();
        let id = self.next_id;
        self.next_id += 1;
        self.tabs.push(Tab::new(id, webview, seat.bot, self.screen.clone(), self.pace.clone()));
        self.select(id);
        id
    }

    fn edit(&mut self, cmd: editor::Cmd, runtime: &Handle, proxy: &EventLoopProxy<AppEvent>) {
        let shell = &mut self.shell;
        match cmd {
            editor::Cmd::Open(file) => {
                let draft = shell.editor.as_ref().filter(|e| e.changed());
                if draft.is_some_and(|e| e.file != file) {
                    // One draft at a time, and never thrown away without a word.
                    shell.notice = Some("Save or discard the flow in the editor first.".into());
                } else if draft.is_none() {
                    match Editor::open(file.as_deref()) {
                        Ok(editor) => shell.editor = Some(editor),
                        Err(e) => {
                            shell.notice = Some(e);
                            return;
                        }
                    }
                }
                shell.editing_flow = true;
                self.page_focused = false;
            }
            editor::Cmd::Save { run } => {
                let Some(editor) = &mut shell.editor else { return };
                let new = editor.file.is_none();
                let mut saved = editor.save(Path::new("flows"));
                if let (true, Ok(path)) = (new, &saved)
                    && let Err(e) = bots::give(Path::new(""), path, &shell.bot)
                {
                    saved = Err(e);
                }
                editor.note = Some(saved.clone().map(|_| "Saved".into()));
                self.reload();
                if let (true, Ok(path)) = (run, saved) {
                    match flow::load(&path) {
                        Ok(flow) => {
                            self.shell.editing_flow = false;
                            self.run_flow_from_window(flow, runtime, proxy);
                        }
                        Err(e) => self.shell.notice = Some(e),
                    }
                }
            }
        }
    }

    fn select(&mut self, id: u64) {
        self.shell.active = id;
        self.shell.grid = false;
        self.shell.uncover();
        if let Some(tab) = self.tabs.iter().find(|t| t.id == id) {
            self.shell.bot = tab.bot.clone();
        }
        for tab in &self.tabs {
            tab.webview.set_focused(tab.id == id);
        }
    }

    /// Remembers the waiting step for its flow, for the rest of this run too.
    /// Whether the flow is still the one the window shows. Hold `schedule::hold` until what was decided is saved.
    fn as_shown(&mut self, path: &Path) -> Result<(), String> {
        let stamp = |f: &Flow| (f.version(), f.changed);
        let shown = self.shell.flows.iter().find(|(p, _)| p == path).and_then(|(_, f)| f.as_ref().ok()).map(stamp);
        if flow::load(path).ok().as_ref().map(stamp) == shown {
            return Ok(());
        }
        self.reload();
        Err("the flow was changed meanwhile. Look at it again first".into())
    }

    fn allow_always(&mut self, id: u64) -> Result<(), String> {
        let whole = self.tab(id).and_then(|t| t.agent.as_ref()).and_then(|a| a.lane_of).unwrap_or(id);
        let of_run = self.tab(whole).and_then(|t| t.agent.as_ref());
        let of_run = of_run.map(|a| (a.version, a.changed, a.limits.permissions.clone()));
        let tab = self.tab(id).ok_or("the tab is closed")?;
        let step = tab.offer.take().ok_or("this button has no words to know it by")?;
        let agent = tab.agent.as_mut().ok_or("the agent has ended")?;
        let file = agent.flow_file.clone().ok_or("this flow is not saved")?;
        let _still = schedule::hold();
        // The yes is for the flow that runs, not for what an agent has made of it since.
        let now = flow::load(&file)?;
        if of_run != Some((now.version(), now.changed, now.permissions.clone())) {
            return Err("the flow was changed while it ran".into());
        }
        let mut approvals = approvals::load(Path::new(""), &file);
        approvals.allow.push(step);
        approvals::save(Path::new(""), &file, &approvals)?;
        let Limits { local, permissions, .. } = &*agent.limits;
        let limits = Arc::new(Limits { local: local.clone(), permissions: permissions.clone(), approvals });
        agent.limits = limits.clone();
        let webview = tab.webview.id();
        self.inbox.agents.borrow_mut().insert(webview, limits);
        self.shell.flows = flow::load_dir(Path::new("flows"));
        Ok(())
    }

    /// Ends a flow's run by itself, not by the person, and writes down how it went.
    fn end_run(&mut self, id: u64, state: State) {
        let Some(tab) = self.tab(id) else { return };
        let Some(agent) = tab.agent.as_mut().filter(|a| !a.state.is_over()) else { return };
        let took = agent.started.elapsed();
        let cost = format!("{} s, {}", took.as_secs(), agent.used);
        agent.cost = Some(cost.clone());
        let (line, error, report) = match &state {
            State::Done(Some(path)) => (format!("Saved {}", path.display()), None, Some(path.clone())),
            State::Failed(e) => (format!("Failed: {e}"), Some(e.clone()), None),
            _ => ("Done".into(), None, None),
        };
        let lane = agent.lane_of.is_some();
        let run = agent.ended(error, report);
        tab.log(line);
        tab.log(cost);
        let worked = matches!(state, State::Done(_));
        tab.stop(state);
        if worked && !lane {
            // What they found is in the report. Those of a flow that failed stay, to be looked at.
            let of_it = |t: &&Tab| t.agent.as_ref().is_some_and(|a| a.lane_of == Some(id));
            let lanes: Vec<_> = self.tabs.iter().filter(of_it).map(|t| t.id).collect();
            for lane in lanes {
                self.close(lane);
                self.select(id);
            }
        }
        if run.as_ref().is_some_and(|r| r.by == SCHEDULE && r.error.is_some()) {
            self.show_problem(id);
        }
        let scheduled = run.as_ref().is_some_and(|r| r.by == SCHEDULE);
        if let Some(run) = run {
            self.write_down(run);
        }
        // Its report is saved and a page takes a lot of memory, so nothing stays open that nobody looks at.
        let seen = self.hidden_since.is_none() && (self.shell.grid || self.shell.active == id);
        if worked && scheduled && !seen {
            self.close(id);
        }
    }

    /// A tab for one path of a parallel part of the flow in tab `whole`, with the same limits.
    fn open_lane(&mut self, whole: u64, name: String, url: Url) -> Result<(u64, u64), String> {
        if self.tabs.len() >= TABS_MAX {
            return Err(format!("{TABS_MAX} tabs are open already. Close some first."));
        }
        let agent = self.tab(whole).and_then(|t| t.agent.as_ref()).ok_or("the flow has ended")?;
        let mut info = AgentInfo::new(name, 0, agent.limits.clone());
        (info.flow_file, info.flow_name) = (agent.flow_file.clone(), agent.flow_name.clone());
        info.unsure = agent.unsure.clone();
        (info.by, info.task, info.lane_of) = (agent.by.clone(), agent.task.clone(), Some(whole));
        let motion = self.tab(whole).map(|t| t.motion).unwrap_or_default();
        let (front, grid) = (self.shell.active, self.shell.grid);
        let bot = self.tab(whole).map(|t| t.bot.clone()).ok_or("the flow has ended")?;
        let seat = self.seat(&bot)?;
        info.run = self.new_run();
        let run = info.run;
        let id = self.open_agent_tab(seat, info.name.clone(), url, info.limits.clone());
        if let Some(tab) = self.tab(id) {
            (tab.agent, tab.motion, tab.recorded) = (Some(info), motion, Some(vec![]));
        }
        // All of them can be seen at work, unless the person is looking at something else.
        self.select(front);
        self.shell.grid = grid || front == whole;
        Ok((id, run))
    }

    /// Never the page's or the model's words, which could pass for 9Flow's own.
    fn needs_you(&self) -> String {
        let waits = |t: &&Tab| t.waits_for_person();
        let agent = self.tabs.iter().rev().find(waits).and_then(|t| t.agent.as_ref());
        let name = agent.map(|a| &a.flow_name).filter(|n| !n.is_empty()).map_or("An agent", |n| n);
        match agent.map(|a| &a.state) {
            Some(State::NeedsPerson(why)) if why == tab::CAPTCHA => {
                format!("{name} stopped at a CAPTCHA. Complete it in 9Flow and it goes on.")
            }
            Some(State::Approval(_)) => format!("{name} asks for your OK in 9Flow."),
            _ => format!("{name} is waiting for you in 9Flow."),
        }
    }

    /// Stops the tabs of a parallel part whose flow has ended.
    fn end_lanes(&mut self) {
        let works = |t: &Tab| t.agent.as_ref().is_some_and(|a| !a.state.is_over());
        let live: Vec<_> = self.tabs.iter().filter(|t| works(t)).map(|t| t.id).collect();
        for tab in &mut self.tabs {
            let whole = tab.agent.as_ref().filter(|a| !a.state.is_over()).and_then(|a| a.lane_of);
            if whole.is_some_and(|w| !live.contains(&w)) {
                tab.stop(State::Stopped);
            }
        }
    }

    /// Opens or closes the chat's own window, as the person has it now.
    fn place_chat(&mut self, event_loop: &ActiveEventLoop) {
        let wanted =
            self.shell.settings.chat == ChatMode::Window && self.shell.chat.open && self.hidden_since.is_none();
        match &mut self.chat {
            Some(chat) if wanted && self.shell.chat.wants_person() => return chat.redraw(),
            None if wanted => match ChatWindow::open(event_loop, &self.window, self.shell.chat.wants_person()) {
                Ok(chat) => self.chat = Some(chat),
                Err(e) => {
                    self.shell.notice = Some(format!("The chat could not open a window: {e}"));
                    self.float_chat();
                }
            },
            Some(_) if !wanted => self.chat = None,
            _ => return,
        }
        // Everything else counts on the browser's graphics being the current ones.
        let _ = self.context.make_current();
        self.window.request_redraw();
    }

    /// Back to the bubble over the page.
    fn float_chat(&mut self) {
        self.shell.chat.open = false;
        let mut settings = self.shell.settings.clone();
        settings.chat = ChatMode::Float;
        self.shell.cmds.push(Cmd::SaveSettingsOfApp(settings));
    }

    fn chat_event(&mut self, event: WindowEvent, runtime: &Handle, proxy: &EventLoopProxy<AppEvent>) {
        let Some(chat) = &mut self.chat else { return };
        let close = match event {
            WindowEvent::CloseRequested => true,
            WindowEvent::RedrawRequested => {
                let close = chat.draw(&mut self.shell, &self.tabs);
                let _ = self.context.make_current();
                close
            }
            event => {
                chat.input(&event);
                false
            }
        };
        if close {
            self.float_chat();
        }
        self.obey(runtime, proxy);
    }

    /// Does what the person asked for in either window.
    fn obey(&mut self, runtime: &Handle, proxy: &EventLoopProxy<AppEvent>) {
        let cmds = std::mem::take(&mut self.shell.cmds);
        if cmds.is_empty() {
            return;
        }
        for cmd in cmds {
            if matches!(cmd, Cmd::Edit(_)) {
                // It may have been asked for in the chat's window, and opens in this one.
                self.window.focus_window();
            }
            self.command(cmd, runtime, proxy);
        }
        self.redraw();
    }

    /// Both windows, after something changed that either may show.
    fn redraw(&mut self) {
        self.window.request_redraw();
        if let Some(chat) = &mut self.chat {
            chat.redraw();
        }
    }

    fn hide(&mut self) {
        self.window.set_visible(false);
        self.hidden_since = Some(Instant::now());
        #[cfg(target_os = "macos")]
        crate::background::in_dock(false);
    }

    /// `front` also gives it the keyboard, which only the person may ask for.
    fn show(&mut self, front: bool) {
        if self.tabs.is_empty() {
            self.open_home();
        }
        #[cfg(target_os = "macos")]
        if self.hidden_since.is_some() {
            crate::background::in_dock(true);
        }
        self.hidden_since = None;
        if front {
            self.window.set_visible(true);
            self.window.set_minimized(false);
            self.window.focus_window();
        } else {
            #[cfg(target_os = "macos")]
            crate::background::show_quietly(&self.window);
            #[cfg(not(target_os = "macos"))]
            self.window.set_visible(true);
        }
        self.window.request_redraw();
    }

    /// Lets the person see where a flow that ran by itself has stopped.
    fn show_problem(&mut self, id: u64) {
        // In a window they already have open, they may be in the middle of something else.
        if self.hidden_since.is_some() {
            self.select(id);
        }
        self.show(false);
    }

    fn stop_flows(&mut self) {
        let works = |t: &&Tab| t.agent.as_ref().is_some_and(|a| a.task.is_some() && !a.state.is_over());
        let all: Vec<_> = self.tabs.iter().filter(works).map(|t| t.id).collect();
        for id in all {
            self.stop_run(id);
        }
    }

    /// The person ends what an agent does in this tab.
    fn stop_run(&mut self, id: u64) {
        let Some(tab) = self.tab(id) else { return };
        let going = tab.agent.as_ref().filter(|a| !a.state.is_over());
        let (works, run) = (going.is_some(), going.and_then(|a| a.ended(Some(history::STOPPED.into()), None)));
        if works {
            tab.log(history::STOPPED.into());
        }
        tab.stop(State::Stopped);
        if let Some(run) = run {
            self.write_down(run);
        }
    }

    fn all_tabs_show(&self) -> bool {
        self.shell.grid && !self.shell.editing_flow && self.hidden_since.is_none()
    }

    /// Lets the engine draw. Pages in other tabs count on it too: their animations go on with each picture drawn.
    fn paint_pages(&mut self) {
        let changed = !self.inbox.repaint.take().is_empty();
        if self.all_tabs_show() {
            // Those without a picture first, then the oldest one.
            let next = self.tabs.iter_mut().min_by_key(|t| t.small.as_ref().map(|(_, at)| *at));
            if let Some(tab) = next
                && self.screen.turn()
            {
                let old = tab.small.take().map(|(picture, _)| picture);
                tab.small = Some((self.screen.small(&tab.webview, 2, old), Instant::now()));
            } else if let Some(tab) = self.tabs.iter().find(|t| changed && self.screen.holds(&t.webview)) {
                self.screen.paint(&tab.webview);
            }
            return;
        }
        // What the screen holds may be out of date after the view of all tabs.
        let changed = self.tabs.iter_mut().fold(changed, |changed, t| t.small.take().is_some() || changed);
        let Some(tab) = self.active().or(self.tabs.first()) else { return };
        if changed || !self.screen.holds(&tab.webview) {
            self.screen.paint(&tab.webview);
        }
    }

    /// What drawing does otherwise. macOS does not ask for that while the window cannot be seen, and pages would stand
    /// still.
    fn keep_going(&mut self) {
        if self.hidden_since.is_some() || self.drawn.elapsed() > Duration::from_millis(100) {
            self.paint_pages();
        }
        #[cfg(target_os = "macos")]
        if let Some(background) = &mut self.background {
            use crate::background::Need;
            let running = self.tabs.iter().filter_map(|t| t.agent.as_ref()).filter(|a| !a.state.is_over());
            let running: Vec<_> = running.map(|a| a.flow_name.as_str()).collect();
            // A question may wait all night, and the computer need not be awake for it.
            let works = |t: &Tab| t.agent.as_ref().is_some_and(|a| !a.state.is_over()) && !t.waits_for_person();
            let need = match (!self.tabs.iter().any(works), self.shell.settings.let_sleep) {
                (false, false) => Need::Awake,
                (true, _) if self.shell.schedules.is_empty() => Need::Nothing,
                _ => Need::Speed,
            };
            background.update(&running, need);
        }
    }

    fn send(&mut self, cmd: send_ui::Cmd, runtime: &Handle, proxy: &EventLoopProxy<AppEvent>) {
        let (home, proxy) = (Path::new(""), proxy.clone());
        let done = match cmd {
            send_ui::Cmd::Add { flow, step, place } => {
                let step = step.map_or_else(|| flow::add_send(&flow, &place.step_name()), Ok);
                step.and_then(|step| sends::save(home, &flow, &step, Some(place)))
            }
            send_ui::Cmd::Remove { flow, step } => {
                sends::save(home, &flow, &step, None).and_then(|()| flow::remove_send(&flow, &step))
            }
            send_ui::Cmd::Try(place) => {
                let text = "This is a test from 9Flow.\n\n| Test |\n|---|\n| It works |\n".into();
                let report = sends::Report { title: "Test from 9Flow".into(), text };
                runtime.spawn(async move {
                    let result = sends::deliver(&place, &report).await;
                    let _ = proxy.send_event(AppEvent::Tried(result));
                });
                return;
            }
            #[cfg(target_os = "macos")]
            send_ui::Cmd::SaveKey(key) => {
                let saved = crate::keychain::save_composio(&key);
                self.shell.send.note = Some(saved.map(|()| "Saved in your Keychain.".into()));
                return;
            }
            send_ui::Cmd::Accounts => {
                runtime.spawn(async move {
                    let found = async { composio::Client::saved()?.accounts().await }.await;
                    let _ = proxy.send_event(AppEvent::Composio(composio::News::Accounts(found)));
                });
                return;
            }
            send_ui::Cmd::Tools { app, search } => {
                runtime.spawn(async move {
                    let found = async { composio::Client::saved()?.tools(&app, &search).await }.await;
                    let _ = proxy.send_event(AppEvent::Composio(composio::News::Tools(found)));
                });
                return;
            }
        };
        match done {
            Ok(()) => self.shell.send.close(),
            Err(e) => self.shell.send.note = Some(Err(e)),
        }
        self.shell.flows = flow::load_dir(Path::new("flows"));
    }

    #[cfg_attr(not(target_os = "macos"), expect(unused_variables))]
    fn share(&mut self, cmd: share_ui::Cmd, proxy: &EventLoopProxy<AppEvent>) {
        let desk = &mut self.shell.desk;
        let done = match cmd {
            #[cfg(target_os = "macos")]
            share_ui::Cmd::Choose => return crate::dialogs::open(proxy),
            #[cfg(target_os = "macos")]
            share_ui::Cmd::SaveAs(name) => {
                let then = |path| Cmd::Share(share_ui::Cmd::Export(path));
                return crate::dialogs::save(&name, share::EXTENSION, then, proxy);
            }
            share_ui::Cmd::Set { flow, input, value } => share::save_input(Path::new(""), &flow, &input, &value)
                .map(|()| None)
                .map_err(|e| format!("Not saved: {e}")),
            share_ui::Cmd::Export(path) => {
                let written = desk.text().and_then(|t| std::fs::write(&path, t).map_err(|e| e.to_string()));
                written.map(|()| Some(format!("Saved {}", path.display()))).map_err(|e| format!("Not saved: {e}"))
            }
            share_ui::Cmd::Import(path) => share::import(&path).map(|flow| {
                desk.arrived = Some(flow);
                self.shell.side = Some(ui::Side::Flows);
                None
            }),
            share_ui::Cmd::Add => {
                let Some(flow) = &desk.arrived else { return };
                let added = share::add(flow, Path::new("flows"));
                let given = added.and_then(|path| bots::give(Path::new(""), &path, &self.shell.bot));
                given.map(|_| Some(format!("Added \"{}\"", flow.name))).inspect(|_| desk.arrived = None)
            }
        };
        desk.note = done.transpose();
        self.reload();
        self.window.request_redraw();
    }

    fn bots(&mut self, cmd: bots_ui::Cmd, proxy: &EventLoopProxy<AppEvent>) -> Result<(), String> {
        let home = Path::new("");
        match cmd {
            bots_ui::Cmd::Choose(id) => self.choose_bot(&id),
            bots_ui::Cmd::Add => {
                let id = bots::add(home)?;
                self.shell.bots = bots::load(home);
                self.shell.bot_form.name(&id, "");
                self.shell.side = Some(ui::Side::Bot);
                self.choose_bot(&id)
            }
            bots_ui::Cmd::Rename(id, name) => bots::rename(home, &id, &name),
            bots_ui::Cmd::Give(flow, id) => {
                if self.tabs.iter().any(|t| {
                    t.agent.as_ref().is_some_and(|a| a.flow_file.as_ref() == Some(&flow) && !a.state.is_over())
                }) {
                    return Err("This flow is running. Stop it first.".into());
                }
                bots::give(home, &flow, &id)
            }
            #[cfg(target_os = "macos")]
            bots_ui::Cmd::SaveAs(id, password) => {
                let name =
                    self.shell.bots.as_ref().map_err(Clone::clone)?.get(&id).ok_or("This bot is gone.")?.name.clone();
                let then = move |path| Cmd::Bots(bots_ui::Cmd::Export(id.clone(), password.clone(), path));
                crate::dialogs::save(&name, bot_file::EXTENSION, then, proxy);
                Ok(())
            }
            bots_ui::Cmd::Export(id, password, path) => {
                let written = self.bot_to_file(&id).and_then(|bot| bot_file::write(&bot, &password));
                let written = written.and_then(|bytes| std::fs::write(&path, bytes).map_err(|e| e.to_string()));
                let said = written.map(|()| format!("Saved {}", path.display())).map_err(|e| format!("Not saved: {e}"));
                self.shell.bot_form.note = Some(said);
                Ok(())
            }
            #[cfg(target_os = "macos")]
            bots_ui::Cmd::ChooseFile => {
                crate::dialogs::open_bot(proxy);
                Ok(())
            }
            bots_ui::Cmd::Picked(path) => {
                self.shell.bot_form.open(path);
                self.shell.side = Some(ui::Side::Bot);
                Ok(())
            }
            bots_ui::Cmd::Open(path, password) => {
                self.shell.bot_form.opened(bot_file::read(&path, &password));
                Ok(())
            }
            bots_ui::Cmd::Take => {
                let Some(bot) = self.shell.bot_form.take() else { return Ok(()) };
                let names =
                    self.shell.flows.iter().filter_map(|(_, f)| f.as_ref().ok()).map(|f| f.name.clone()).collect();
                let id = bot_file::add(&bot, home, names)?;
                self.reload();
                self.choose_bot(&id)
            }
            bots_ui::Cmd::Remove(id) => {
                let seat = self.seat(&id)?;
                bots::remove(home, &id)?;
                self.shell.bot = bots::MAIN.into();
                let tabs: Vec<_> = self.tabs.iter().filter(|t| t.bot == id).map(|t| t.id).collect();
                for tab in tabs {
                    self.close(tab);
                }
                let Some(folder) = seat.folder else { return Ok(()) };
                self.servo.close_profile(&folder);
                std::fs::remove_dir_all(&folder)
                    .map_err(|e| format!("Its sign-ins are still in {}: {e}", folder.display()))
            }
        }
    }

    fn bot_to_file(&self, id: &str) -> Result<bot_file::Bot, String> {
        let bots = self.shell.bots.as_ref().map_err(Clone::clone)?;
        let name = bots.get(id).ok_or("This bot is gone.")?.name.clone();
        let mut flows = vec![];
        for (path, flow) in self.shell.flows.iter().filter(|(path, _)| bots.of(path).id == id) {
            // A backup without one of the flows would only be noticed when it is needed.
            let flow = flow.as_ref().map_err(|e| format!("{}: {e}", path.display()))?;
            let file = std::path::absolute(path).map_err(|e| e.to_string())?;
            flows.push((flow.clone(), self.shell.schedules.get(&file).cloned()));
        }
        Ok(bot_file::Bot { name, flows })
    }

    /// Goes to a tab of this bot, so that the panel, the chat and new tabs all mean the same one.
    fn choose_bot(&mut self, id: &str) -> Result<(), String> {
        self.seat(id)?;
        self.shell.editing_flow = false;
        match self.tabs.iter().rev().find(|t| t.bot == id).map(|t| t.id) {
            Some(tab) => self.select(tab),
            None => {
                // An empty tab of the bot before is of no more use.
                let empty = self.active().filter(|t| t.is_home()).map(|t| t.id);
                self.shell.bot = id.to_owned();
                self.open_home();
                if let Some(empty) = empty {
                    self.close(empty);
                }
            }
        }
        Ok(())
    }

    /// Reads the files again after something was written.
    fn reload(&mut self) {
        self.shell.flows = flow::load_dir(Path::new("flows"));
        self.shell.bots = bots::load(Path::new(""));
        if let Some(editor) = &mut self.shell.editor {
            editor.refresh();
        }
        // A new flow drops the schedule of an old one at its place.
        if let (true, Ok(all)) = (self.profile.is_some(), schedule::load(Path::new(""))) {
            self.shell.schedules = all;
        }
    }

    /// What agents outside do can be watched, even if 9Flow was in the background. The keyboard stays where it is.
    fn show_agents(&mut self) {
        if self.hidden_since.is_some() {
            if let Some(id) = self.tabs.last().map(|t| t.id) {
                self.select(id);
            }
            self.show(false);
        }
    }

    fn run_state(&self, tabs: Option<Vec<u64>>) -> Vec<Value> {
        let state = |t: &Tab| {
            let agent = t.agent.as_ref().filter(|a| a.task.is_some())?;
            // One of its tabs may be the one that waits.
            let lanes = self.tabs.iter().filter(|l| l.waits_for_person()).filter_map(|l| l.agent.as_ref());
            let lane = lanes.filter(|l| l.lane_of == Some(t.id)).map(|l| &l.state).next();
            let now = lane.filter(|_| matches!(agent.state, State::Working)).unwrap_or(&agent.state);
            let (state, needs) = match now {
                State::Working => ("running", None),
                State::NeedsPerson(what) | State::Approval(what) => ("waiting for the person", Some(what)),
                State::Done(_) => ("done", None),
                State::Failed(_) => ("failed", None),
                State::Stopped => ("stopped by the person", None),
            };
            let error = if let State::Failed(e) = &agent.state { Some(e) } else { None };
            let report = if let State::Done(Some(path)) = &agent.state { std::path::absolute(path).ok() } else { None };
            Some(
                json!({"tab": t.id, "bot": t.bot, "flow": agent.flow_name, "agent": agent.name, "state": state, "needs": needs,
                "error": error, "report": report, "cost": agent.cost, "log": agent.log}),
            )
        };
        match tabs {
            None => self.tabs.iter().filter_map(state).collect(),
            Some(ids) => {
                let of = |id: &u64| self.tabs.iter().find(|t| t.id == *id).and_then(state);
                ids.iter().map(|id| of(id).unwrap_or(json!({"tab": id, "state": "closed by the person"}))).collect()
            }
        }
    }

    fn collect_lesson(&mut self, id: u64) {
        let actions = self.outside_tab(id).map(Tab::take_recorded).unwrap_or_default();
        if let Some(lesson) = self.lessons.get_mut(&id) {
            lesson.did(actions);
        }
    }

    /// An agent outside shows a flow in its own tab, as the chat does in the person's.
    fn lesson(&mut self, id: u64, what: Lesson) -> Result<String, String> {
        self.collect_lesson(id);
        let page = self.outside_tab(id).ok_or(NO_TAB)?.webview.url();
        if let Lesson::Load(flow) = what {
            let lesson = Teach::load(*flow);
            let step = |(i, t): (usize, &teach::Taught)| format!("{}. {}: {}", i + 1, t.step.name, t.step.wording());
            let steps: Vec<_> = lesson.steps.iter().enumerate().map(step).collect();
            self.lessons.insert(id, lesson);
            return Ok(steps.join("\n"));
        }
        let lesson = self.lessons.entry(id).or_default();
        if lesson.start.is_none() {
            lesson.start = page;
        }
        match what {
            Lesson::Load(_) => unreachable!("handled above"),
            Lesson::Change(change) => lesson.change(change),
            Lesson::Take(take) => lesson.takes(take).map(|()| String::new()),
            Lesson::Saved(path) => {
                lesson.saved_as(Some(path));
                Ok(String::new())
            }
        }
    }

    fn write_down(&mut self, run: history::Run) {
        if run.by == SCHEDULE && run.error.is_some() && !run.stopped() {
            notify("A scheduled flow did not work. Open 9Flow to see why.");
        }
        if let Err(e) = history::add(Path::new(""), &run) {
            self.shell.notice = Some(format!("The run was not written down: {e}"));
        }
        self.shell.runs.push(run);
        self.forget_runs();
    }

    /// Once a day, and at the start.
    fn forget_runs(&mut self) {
        let (now, days) = (Local::now(), self.shell.settings.keep_runs());
        // Another 9Flow may be at work in the same folder, and only one has the sign-ins.
        if days == 0 || self.profile.is_none() || self.forgot.replace(now.date_naive()) == Some(now.date_naive()) {
            return;
        }
        let day = now - chrono::TimeDelta::days(days.into());
        let home = Path::new("");
        match history::forget(home, day).and_then(|any| proof::forget(home, day.into()).map(|()| any)) {
            Ok(true) => self.shell.runs = history::load(home),
            Ok(false) => {}
            Err(e) => self.shell.notice = Some(format!("Old runs were not deleted. {e}")),
        }
    }

    /// Reads the list of ads and trackers, and gets a new one when it is time.
    fn block_ads(&mut self, runtime: &Handle, proxy: &EventLoopProxy<AppEvent>) {
        let (list, on) = (&self.inbox.blocklist, self.shell.settings.block_ads);
        let was_on = list.on.replace(on);
        let turned_on = on && !was_on;
        if !on || !turned_on && Instant::now() < self.list_check {
            return;
        }
        self.list_check = Instant::now() + LIST_CHECK;
        let (hosts, old) = blocklist::load(Path::new(""));
        if turned_on {
            list.set(hosts);
        }
        if old {
            let proxy = proxy.clone();
            runtime.spawn(async move {
                let _ = proxy.send_event(AppEvent::Blocklist(blocklist::fetch(Path::new("")).await));
            });
        }
    }

    /// Starts the flows whose time has come.
    fn run_due(&mut self, runtime: &Handle, proxy: &EventLoopProxy<AppEvent>) {
        if Instant::now() < self.due_check {
            return;
        }
        self.due_check = Instant::now() + DUE_CHECK;
        self.block_ads(runtime, proxy);
        let now = Local::now();
        let due: Vec<_> = self.shell.schedules.iter().filter(|(_, s)| s.due(now)).map(|(p, _)| p.clone()).collect();
        for path in due {
            let still = schedule::hold();
            // An agent may have changed the flow just now, which takes it off.
            if let Ok(all) = schedule::load(Path::new(""))
                && !all.get(&path).is_some_and(|s| s.due(now))
            {
                self.shell.schedules = all;
                continue;
            }
            let of_flow = |t: &Tab| {
                let file = t.agent.as_ref().and_then(|a| a.flow_file.as_ref());
                file.is_some_and(|f| std::path::absolute(f).is_ok_and(|f| f == path))
            };
            let over = |t: &Tab| t.agent.as_ref().is_none_or(|a| a.state.is_over());
            let busy = self.tabs.iter().any(|t| of_flow(t) && !over(t));
            // Its last run has been seen or written down, and tabs must not pile up over days.
            let old: Vec<_> = self.tabs.iter().filter(|t| of_flow(t) && over(t)).map(|t| t.id).collect();
            old.into_iter().for_each(|id| self.close(id));

            // Written before it starts: after a crash midway, a purchase must not start over.
            let mut schedule = self.shell.schedules[&path].clone();
            schedule.last = now;
            // Its file was deleted or renamed, and trying again every day would only repeat that.
            schedule.paused = !path.exists();
            let watch = schedule.show;
            let marked = schedule::save(Path::new(""), &path, Some(schedule.clone()));
            self.shell.schedules.insert(path.clone(), schedule);
            // Read before anyone may change it again, so that what runs is what was scheduled.
            let flow = flow::load(&path);
            drop(still);
            let started = marked.and_then(|()| {
                if busy {
                    return Err("Left out, because the run before had not ended.".into());
                }
                // The person goes on with what they had in front.
                let (active, grid) = (self.shell.active, self.shell.grid);
                let result = self.run_flow(flow?, SCHEDULE, runtime, proxy);
                if watch && self.hidden_since.is_some() {
                    self.show(false);
                } else if self.tabs.iter().any(|t| t.id == active) {
                    self.select(active);
                    self.shell.grid = grid;
                }
                result
            });
            if let Err(e) = started {
                self.show(false);
                self.write_down(history::Run {
                    flow: path,
                    agent: String::new(),
                    by: SCHEDULE.into(),
                    started: now,
                    seconds: 0,
                    error: Some(e),
                    report: None,
                    calls: 0,
                    tokens_in: 0,
                    tokens_out: 0,
                    version: 0,
                    steps: vec![],
                });
            }
        }
    }

    fn new_run(&mut self) -> u64 {
        self.runs += 1;
        self.runs
    }

    fn open_agent_tab(&mut self, seat: Seat, name: String, url: Url, limits: limits::Shared) -> u64 {
        let at = self.pace.book(&url, Instant::now());
        let later = at > Instant::now();
        let blank = || Url::parse("about:blank").expect("fixed address");
        let id = self.open_tab(seat, if later { blank() } else { url.clone() });
        let inbox = self.inbox.clone();
        if let Some(tab) = self.tab(id) {
            let webview = tab.webview.id();
            tab.agent = Some(AgentInfo::new(name, 0, limits.clone()));
            inbox.agents.borrow_mut().insert(webview, limits);
            if later {
                tab.visit_at(url, at);
            }
        }
        id
    }

    /// A tab opened over MCP. The person's own tabs and those of flows are out of reach there.
    fn outside_tab(&mut self, id: u64) -> Option<&mut Tab> {
        self.tab(id).filter(|t| t.agent.as_ref().is_some_and(|a| a.task.is_none()))
    }

    fn run_flow_from_window(&mut self, flow: Flow, runtime: &Handle, proxy: &EventLoopProxy<AppEvent>) {
        self.shell.notice = self.run_flow(flow, YOU, runtime, proxy).err();
    }

    fn run_flow(
        &mut self,
        flow: Flow,
        by: &str,
        runtime: &Handle,
        proxy: &EventLoopProxy<AppEvent>,
    ) -> Result<Vec<u64>, String> {
        // Before the answers are filled in: a test with other answers is still a test of this flow.
        let (version, changed) = (flow.version(), flow.changed);
        let flow = share::filled(flow)?;
        if self.tabs.len() + flow.agents.len() > TABS_MAX {
            return Err(format!("This flow would open more than {TABS_MAX} tabs. Close some first."));
        }
        // Read afresh: an agent may have just made this flow for another bot.
        let bot = match &flow.path {
            Some(path) => bots::load(Path::new(""))?.of(path).id.clone(),
            None => bots::MAIN.into(),
        };
        let seat = self.seat(&bot)?;
        // All or nothing: a missing key must not leave half the agents running.
        let steps: Vec<_> = flow.steps.iter().skip(1).cloned().collect();
        let needs_model = if steps.is_empty() {
            flow.agents.iter().any(|a| a.script.is_empty())
        } else {
            // Reading ends in a report, which only a model can write.
            let split =
                |(ix, s): (usize, &flow::Step)| s.kind == flow::Kind::Split && !branch::needs_no_model(&steps, ix);
            steps.iter().any(|s| !s.repeats() || s.kind == flow::Kind::Read) || steps.iter().enumerate().any(split)
        };
        if let Some(step) = steps.iter().find(|s| s.kind == flow::Kind::Send && s.place.is_none()) {
            return Err(format!("\"{}\": {}.", step.name, replay::NO_PLACE));
        }
        let model = match self.model(needs_model) {
            Err(e) if needs_model => return Err(e),
            // A flow from memory runs without one, and says so if it does need it after all.
            other => other.unwrap_or_else(|_| replay::Model {
                provider: self.provider(),
                key: String::new(),
                name: String::new(),
                backup: None,
            }),
        };
        let brains: Result<Vec<_>, _> = match steps.is_empty() {
            true => flow.agents.iter().map(|a| Brain::new(a, &model).map(Some)).collect(),
            false => Ok(vec![None]),
        };
        let brains = brains?;
        let many = flow.agents.len() > 1;
        let file = flow.path.as_ref().and_then(|p| std::path::absolute(p).ok());
        let before =
            self.shell.runs.iter().rev().filter(|r| Some(&r.flow) == file.as_ref()).find_map(|r| r.report.clone());
        let seen = file.as_ref().filter(|_| flow.plain_report && flow.only_changes).map(|f| changes::file(f));
        let plan = replay::Plan {
            steps,
            rules: flow.rules.clone(),
            plain_report: flow.plain_report,
            // The last report may only say that nothing changed.
            before: seen.clone().filter(|s| s.exists()).or(before),
            seen,
            proof: flow.pictures.then(|| Proof::new(&flow.name).map(Arc::new)).transpose()?,
        };
        let mut tabs = vec![];
        let starts: Result<Vec<_>, _> = flow.agents.iter().map(|a| crate::web_url(&a.start)).collect();
        for ((spec, url), brain) in flow.agents.into_iter().zip(starts?).zip(brains) {
            let limits = Arc::new(Limits {
                local: vec![url.clone()],
                permissions: flow.permissions.clone(),
                approvals: flow.approvals.clone(),
            });
            let id = self.open_agent_tab(seat.clone(), spec.name.clone(), url, limits);
            tabs.push(id);
            let run = self.new_run();
            let (kit, parts) = (Kit::Flow, Default::default());
            let (flow_name, attended) = (flow.name.clone(), by == YOU);
            let checked = by != SCHEDULE;
            let job = Job {
                tab: id,
                run,
                flow: flow_name,
                name: spec.name,
                kit,
                attended,
                checked,
                first: 0,
                parts,
                halted: Default::default(),
                acts: Default::default(),
            };
            let task = match brain {
                Some(brain) => runtime.spawn(agent::run(job, brain, proxy.clone())),
                None => runtime.spawn(agent::run_steps(job, plan.clone(), model.clone(), proxy.clone())),
            };
            if let Some(agent) = self.tab(id).and_then(|t| t.agent.as_mut()) {
                agent.run = run;
                agent.flow_file = flow.path.clone();
                agent.by = by.to_owned();
                (agent.version, agent.changed) = (version, changed);
                agent.flow_name = flow.name.clone();
                agent.task = Some(task.abort_handle());
            }
            if let Some(tab) = self.tab(id) {
                tab.motion = flow.motion;
                tab.recorded = (!plan.steps.is_empty()).then(Vec::new);
            }
        }
        self.shell.grid = many;
        Ok(tabs)
    }

    fn provider(&self) -> Provider {
        self.shell.settings.provider.unwrap_or(Provider::Claude)
    }

    /// The person's choice of model, with the key it needs.
    fn model(&self, needed: bool) -> Result<replay::Model, String> {
        let mut model = self.model_of(self.provider(), needed)?;
        let backup = self.shell.settings.backup.filter(|b| *b != model.provider);
        // Without it the flow still runs.
        model.backup = backup.and_then(|b| self.model_of(b, needed).ok()).map(Box::new);
        Ok(model)
    }

    fn model_of(&self, provider: Provider, needed: bool) -> Result<replay::Model, String> {
        let model = self.shell.settings.model(provider);
        if model.is_empty() && provider.usual_model().is_none() {
            return Err(format!("Choose a model of {} in Settings, under AI models.", provider.name()));
        }
        // Read only when a run needs it, because macOS may stop to ask the person.
        let key = if needed { self.key(provider)? } else { self.typed_key(provider) };
        Ok(replay::Model { provider, key, name: model, backup: None })
    }

    fn typed_key(&self, provider: Provider) -> String {
        let typed = self.shell.accounts.keys.get(&provider).map(|k| k.trim().to_owned()).filter(|k| !k.is_empty());
        typed.or_else(|| provider.key_in_environment()).unwrap_or_default()
    }

    /// As typed, from the environment, or saved. Empty for a provider that needs none.
    fn key(&self, provider: Provider) -> Result<String, String> {
        let key = self.typed_key(provider);
        if !key.is_empty() || provider.key().is_none() {
            return Ok(key);
        }
        #[cfg(target_os = "macos")]
        if let Some(key) =
            crate::keychain::load(provider).map_err(|e| format!("The saved key could not be read: {e}"))?
        {
            return Ok(key);
        }
        // Claude has other ways in than a key, which its own library finds.
        if provider == Provider::Claude {
            return Ok(key);
        }
        Err(format!("No API key for {}. Add one in Settings, under AI models.", provider.name()))
    }

    fn accounts(&mut self, cmd: settings_ui::Cmd, runtime: &Handle, proxy: &EventLoopProxy<AppEvent>) {
        use settings_ui::{Cmd, News};
        let proxy = proxy.clone();
        let tell = move |news| drop(proxy.send_event(AppEvent::Accounts(news)));
        match cmd {
            Cmd::Look => {
                #[cfg(target_os = "macos")]
                {
                    let saved = Provider::ALL.into_iter().filter(|p| p.key().is_some() && crate::keychain::has(*p));
                    self.shell.accounts.saved = saved.collect();
                }
                runtime.spawn(async move { tell(News::Gpt(codex_account::look().await)) });
            }
            Cmd::SignIn => {
                let work = async move { tell(News::SignedIn(codex_account::sign_in(open_outside).await)) };
                self.shell.accounts.signing_in = Some(runtime.spawn(work).abort_handle());
            }
            Cmd::StopSignIn => {
                if let Some(work) = self.shell.accounts.signing_in.take() {
                    work.abort();
                }
            }
            Cmd::Load(provider) => match self.key(provider) {
                Ok(key) => {
                    let work = async move { tell(News::Models(provider, providers::models(provider, &key).await)) };
                    runtime.spawn(work);
                }
                Err(e) => self.shell.accounts.news(News::Models(provider, Err(e))),
            },
            #[cfg(target_os = "macos")]
            Cmd::SaveKey(provider) => {
                let key = self.typed_key(provider);
                let accounts = &mut self.shell.accounts;
                let note = match crate::keychain::save(provider, &key) {
                    Ok(()) => {
                        accounts.keys.remove(&provider);
                        accounts.saved.insert(provider);
                        "Saved in your Keychain.".into()
                    }
                    Err(e) => format!("Not saved: {e}"),
                };
                accounts.notes.insert(provider, note);
            }
            #[cfg(target_os = "macos")]
            Cmd::ForgetKey(provider) => {
                let accounts = &mut self.shell.accounts;
                let note = match crate::keychain::forget(provider) {
                    Ok(()) => {
                        accounts.saved.remove(&provider);
                        accounts.forget_models(provider);
                        "No key is saved now.".into()
                    }
                    Err(e) => format!("Not removed: {e}"),
                };
                accounts.notes.insert(provider, note);
            }
            Cmd::Open(page) => self.shell.notice = open_outside(page).err(),
        }
    }

    /// The person said something in the chat, about the page in front.
    fn teach(&mut self, text: &str, runtime: &Handle, proxy: &EventLoopProxy<AppEvent>) {
        let page = self.active().and_then(|t| t.webview.url()).filter(|u| crate::web_url(u.as_str()).is_ok());
        let Some(page) = page else {
            self.shell.teach.agent_says("Open a website first.");
            return;
        };
        let task = self.shell.teach.say(text, &page);
        self.start_lesson(page, &task, runtime, proxy);
    }

    fn repeat_lesson(&mut self, runtime: &Handle, proxy: &EventLoopProxy<AppEvent>) {
        let Some((start, task)) = self.shell.teach.again() else { return };
        if self.start_lesson(start.clone(), &task, runtime, proxy)
            && let Some(tab) = self.active()
        {
            tab.webview.load(start);
        }
    }

    /// Puts the agent to work in the tab in front, which gets an agent's limits until it is done.
    fn start_lesson(&mut self, page: Url, task: &str, runtime: &Handle, proxy: &EventLoopProxy<AppEvent>) -> bool {
        let id = self.shell.active;
        let busy = |t: &Tab| t.agent.as_ref().is_some_and(|a| !a.state.is_over());
        if self.shell.teach.tab.is_some() || self.active().is_none_or(busy) {
            self.shell.teach.agent_says("An agent is still working in this tab. Stop it first, or use another tab.");
            return false;
        }
        let brain = self.model(true).and_then(|model| Brain::with(task, Kit::Teach, &model));
        let brain = match brain {
            Ok(brain) => brain,
            Err(e) => {
                self.shell.teach.agent_says(e);
                return false;
            }
        };
        let name = "9Flow".to_owned();
        let run = self.new_run();
        let job = Job {
            tab: id,
            run,
            flow: self.shell.teach.name.clone(),
            name: name.clone(),
            attended: true,
            checked: true,
            kit: Kit::Teach,
            first: 0,
            parts: Default::default(),
            halted: Default::default(),
            acts: Default::default(),
        };
        let task = runtime.spawn(agent::run(job, brain, proxy.clone())).abort_handle();
        let limits = Arc::new(Limits { local: vec![page], ..Default::default() });
        if let Some(tab) = self.tab(id) {
            let webview = tab.webview.id();
            tab.recorded = Some(vec![]);
            let mut agent = AgentInfo::new(name, run, limits.clone());
            agent.task = Some(task);
            tab.agent = Some(agent);
            self.inbox.agents.borrow_mut().insert(webview, limits);
        }
        self.lesson_bot = self.tab(id).map(|t| t.bot.clone()).unwrap_or(bots::MAIN.into());
        self.shell.teach.tab = Some(id);
        // Elsewhere it leaves the page free.
        if self.shell.settings.chat == ChatMode::Float {
            self.shell.chat.open = false;
        }
        true
    }

    fn collect_recorded(&mut self) {
        let Some(id) = self.shell.teach.tab else { return };
        if let Some(actions) = self.tab(id).map(Tab::take_recorded) {
            self.shell.teach.did(actions);
        }
    }

    /// Ends the lesson if its tab was closed, stopped or failed.
    fn watch_lesson(&mut self) {
        let Some(id) = self.shell.teach.tab else { return };
        self.collect_recorded();
        let why = match self.tab(id).map(|t| t.agent.as_ref().map(|a| &a.state)) {
            Some(Some(State::Failed(e))) => format!("I could not go on: {e}"),
            Some(Some(state)) if !state.is_over() => return,
            _ => "Stopped. Tell me what to change, or run it again.".into(),
        };
        self.end_lesson(Err(why));
    }

    /// The tab is the person's own again.
    fn end_lesson(&mut self, result: Result<String, String>) {
        let Some(id) = self.shell.teach.tab else { return };
        self.shell.teach.finish(result);
        self.shell.chat.open = true;
        if let Some(tab) = self.tab(id) {
            tab.stop(State::Stopped);
            tab.agent = None;
            tab.recorded = None;
            let webview = tab.webview.id();
            self.inbox.agents.borrow_mut().remove(&webview);
        }
        self.redraw();
    }

    fn close(&mut self, id: u64) {
        self.stop_run(id);
        let place = self.tabs.iter().position(|t| t.id == id).unwrap_or_default();
        self.tabs.retain(|t| t.id != id);
        self.inbox.tidy.soon();
        // Its right neighbor comes to the front, as in other browsers.
        match self.tabs.get(place).or(self.tabs.last()).map(|t| t.id) {
            None => self.open_home(),
            Some(next) if self.shell.active == id => self.select(next),
            _ => {}
        }
    }

    fn command(&mut self, cmd: Cmd, runtime: &Handle, proxy: &EventLoopProxy<AppEvent>) {
        match cmd {
            Cmd::Edit(cmd) => self.edit(cmd, runtime, proxy),
            Cmd::Go(text) => {
                let url = address(&text);
                self.shell.uncover();
                self.inbox.opened.add(&url);
                if let Some(tab) = self.active() {
                    tab.webview.load(url);
                }
                self.page_focused = true;
            }
            Cmd::Back => drop(self.active().map(|t| t.webview.go_back(1))),
            Cmd::Forward => drop(self.active().map(|t| t.webview.go_forward(1))),
            Cmd::Reload => drop(self.active().map(|t| t.webview.reload())),
            Cmd::NewTab => {
                self.shell.editing_flow = false;
                self.open_home();
                self.shell.focus_location = true;
                self.page_focused = false;
            }
            Cmd::Select(id) => {
                self.shell.editing_flow = false;
                self.select(id);
            }
            Cmd::Close(id) => self.close(id),
            Cmd::Accounts(cmd) => self.accounts(cmd, runtime, proxy),
            Cmd::SaveSettings(path, settings) => {
                let saved = flow::save_settings(&path, &settings);
                self.shell.notice = saved.err().map(|e| format!("Not saved: {e}"));
            }
            Cmd::Bots(cmd) => {
                self.shell.notice = self.bots(cmd, proxy).err();
                self.reload();
            }
            Cmd::Say(text) => self.teach(&text, runtime, proxy),
            Cmd::RepeatLesson => self.repeat_lesson(runtime, proxy),
            Cmd::SaveLesson => {
                let new = self.shell.teach.file().is_none();
                let saved = self.shell.teach.save(Path::new("flows"));
                let given = saved.and_then(|()| match self.shell.teach.file().filter(|_| new) {
                    Some(path) => bots::give(Path::new(""), &path, &self.lesson_bot),
                    None => Ok(()),
                });
                if let Err(e) = given {
                    self.shell.teach.agent_says(format!("Not saved: {e}"));
                }
                self.reload();
            }
            Cmd::Run(flow) => self.run_flow_from_window(flow, runtime, proxy),
            Cmd::Answer(id, yes) => {
                if let Some(tab) = self.tab(id) {
                    tab.answer(yes, proxy);
                }
            }
            Cmd::Schedule(path, schedule) => {
                let home = Path::new("");
                let _still = schedule::hold();
                // Taking it off is always right.
                let same = if schedule.is_some() { self.as_shown(&path) } else { Ok(()) };
                let saved =
                    same.and_then(|()| schedule::save(home, &path, schedule)).and_then(|()| schedule::load(home));
                self.shell.notice = match saved {
                    Ok(all) => {
                        self.shell.schedules = all;
                        None
                    }
                    Err(e) => Some(format!("Not scheduled: {e}")),
                };
            }
            Cmd::Send(cmd) => self.send(cmd, runtime, proxy),
            Cmd::Share(cmd) => self.share(cmd, proxy),
            Cmd::Reply(ix, option) => {
                let _ = self.shell.questions.remove(ix).reply.send(option);
            }
            #[cfg(target_os = "macos")]
            Cmd::StartAtLogin(on) => {
                self.shell.notice = crate::login::set(on).err().map(|e| format!("Not changed: {e}"));
                self.shell.at_login = crate::login::is_on();
            }
            Cmd::SaveSettingsOfApp(settings) => {
                let saved = settings::save(Path::new(""), &settings);
                self.shell.notice = saved.err().map(|e| format!("Not saved: {e}"));
                self.pace.gap.set(Duration::from_secs(settings.page_gap().into()));
                lang::choose(settings.language.as_deref());
                self.shell.settings = settings;
            }
            Cmd::SaveApprovals(path, approvals) => {
                let _still = schedule::hold();
                let saved = self.as_shown(&path).and_then(|()| approvals::save(Path::new(""), &path, &approvals));
                self.shell.notice = saved.err().map(|e| format!("Not saved: {e}"));
            }
            Cmd::AllowAlways(id) => {
                if let Err(e) = self.allow_always(id) {
                    self.shell.notice = Some(format!("Allowed once, but not remembered: {e}"));
                }
                if let Some(tab) = self.tab(id) {
                    tab.answer(true, proxy);
                }
            }
            Cmd::Stop(id) => {
                let whole = self.tab(id).and_then(|t| t.agent.as_ref()).and_then(|a| a.lane_of);
                self.stop_run(whole.unwrap_or(id));
            }
            Cmd::OpenReport(path) => {
                if let Err(e) = open_outside(&path) {
                    self.shell.notice = Some(e);
                }
            }
        }
        self.window.request_redraw();
    }

    fn draw(&mut self) {
        self.drawn = Instant::now();
        self.paint_pages();
        if self.context.make_current().is_err() {
            eprintln!("graphics context lost; frame skipped");
            return;
        }
        #[cfg(target_os = "macos")]
        {
            self.shell.window_buttons = self.window.fullscreen().is_none();
            if self.shell.window_buttons {
                crate::title_bar::place_buttons(&self.window, bar::STRIP.into());
            }
        }
        look::begin(&self.egui.egui_ctx);
        let Self { egui, window, shell, tabs, page, .. } = self;
        egui.run(window, |ui| *page = ui::draw(ui, shell, tabs));
        let ppp = self.egui.egui_ctx.pixels_per_point();
        if let Some(rect) = self.page {
            let size = PhysicalSize::new((rect.width() * ppp).max(1.) as u32, (rect.height() * ppp).max(1.) as u32);
            if size != self.page_size {
                self.page_size = size;
            }
        }
        let old_size = self.screen.size();
        for tab in &self.tabs {
            if self.screen.size() != self.page_size {
                tab.webview.resize(self.page_size);
            }
        }
        if self.screen.size() != old_size
            && let Some(tab) = self.active()
        {
            // Its new memory is empty.
            self.screen.paint(&tab.webview);
        }
        self.screen.ready();
        self.context.prepare_for_rendering();
        self.egui.paint(&self.window);
        self.shoot();
        self.context.present();
        if self.egui.egui_ctx.has_requested_repaint() {
            self.window.request_redraw();
        }
    }

    fn shoot(&mut self) {
        let Some(shots) = &mut self.shots else { return };
        if Instant::now() < shots.next {
            return;
        }
        let size = self.window.inner_size();
        let rect = servo::DeviceIntRect::from_size(euclid::Size2D::new(size.width as i32, size.height as i32));
        if let Some(image) = self.context.read_to_image(rect) {
            let path = format!("{}/{:03}.png", shots.dir, shots.count);
            if let Err(e) = image.save(&path) {
                eprintln!("{path}: {e}");
            }
        }
        shots.count += 1;
        shots.next = Instant::now() + Duration::from_secs(1);
    }

    fn input(&mut self, event: WindowEvent) {
        let ppp = self.egui.egui_ctx.pixels_per_point();
        let page = self.page.map(|r| (DevicePoint::new(r.min.x * ppp, r.min.y * ppp), r));
        let chat = &self.shell.chat;
        // A press beside an open menu only closes it.
        let menu = egui::Popup::is_any_open(&self.egui.egui_ctx);
        let over_page = |p: DevicePoint| {
            !menu
                && !page.is_some_and(|(min, _)| chat.has(egui::pos2((min.x + p.x) / ppp, (min.y + p.y) / ppp)))
                && page.is_some_and(|(min, r)| {
                    p.x >= 0. && p.y >= 0. && min.x + p.x < r.max.x * ppp && min.y + p.y < r.max.y * ppp
                })
        };
        let webview = self.active().map(|t| t.webview.clone());
        match &event {
            WindowEvent::ModifiersChanged(m) => {
                let m = m.state();
                self.modifiers = Modifiers::empty();
                self.modifiers.set(Modifiers::SHIFT, m.shift_key());
                self.modifiers.set(Modifiers::CONTROL, m.control_key());
                self.modifiers.set(Modifiers::ALT, m.alt_key());
                self.modifiers.set(Modifiers::META, m.super_key());
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let (Some((min, _)), Some(webview)) = (page, &webview) {
                    self.mouse = DevicePoint::new(position.x as f32 - min.x, position.y as f32 - min.y);
                    if over_page(self.mouse) {
                        webview.notify_input_event(InputEvent::MouseMove(MouseMoveEvent::new(self.mouse.into())));
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let over = over_page(self.mouse);
                let held = self.egui.egui_ctx.pointer_latest_pos().is_some_and(|at| self.shell.grip.has(at));
                if held && !menu && (*state, *button) == (ElementState::Pressed, winit::event::MouseButton::Left) {
                    // Twice in a row makes it large, as a title bar does.
                    let twice = self.gripped.replace(Instant::now()).is_some_and(|t| t.elapsed().as_millis() < 400);
                    if twice {
                        self.window.set_maximized(!self.window.is_maximized());
                    } else {
                        let _ = self.window.drag_window();
                    }
                    return;
                }
                if *state == ElementState::Pressed {
                    self.page_focused = over;
                    if over {
                        self.egui.egui_ctx.memory_mut(|m| m.stop_text_input());
                    }
                }
                if let (true, Some(webview)) = (over, &webview) {
                    let action =
                        if *state == ElementState::Pressed { MouseButtonAction::Down } else { MouseButtonAction::Up };
                    let button = match button {
                        winit::event::MouseButton::Right => MouseButton::Secondary,
                        winit::event::MouseButton::Middle => MouseButton::Auxiliary,
                        _ => MouseButton::Primary,
                    };
                    webview.notify_input_event(InputEvent::MouseButton(MouseButtonEvent::new(
                        action,
                        button,
                        self.mouse.into(),
                    )));
                    return;
                }
            }
            WindowEvent::MouseWheel { delta, .. } if over_page(self.mouse) => {
                let (x, y) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (*x as f64 * 76., *y as f64 * 76.),
                    MouseScrollDelta::PixelDelta(p) => (p.x, p.y),
                };
                if let Some(webview) = &webview {
                    let delta = WheelDelta { x, y, z: 0., mode: WheelMode::DeltaPixel };
                    webview.notify_input_event(InputEvent::Wheel(WheelEvent::new(
                        delta,
                        self.mouse.into(),
                        self.modifiers,
                    )));
                }
                return;
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed && self.shortcut(event, webview.as_ref()) {
                    return;
                }
                if self.page_focused {
                    if let (ElementState::Pressed, Some(webview), Some(key)) = (event.state, &webview, page_key(event))
                    {
                        press_key(webview, key, self.modifiers);
                    }
                    return;
                }
            }
            // Vietnamese and other input methods arrive here, not as keys.
            WindowEvent::Ime(ime) if self.page_focused => {
                let steps = match ime {
                    Ime::Enabled => vec![(CompositionState::Start, String::new())],
                    Ime::Preedit(text, _) => vec![(CompositionState::Update, text.clone())],
                    Ime::Commit(text) => {
                        vec![(CompositionState::Update, text.clone()), (CompositionState::End, text.clone())]
                    }
                    Ime::Disabled => vec![],
                };
                if let Some(webview) = &webview {
                    for (state, data) in steps {
                        webview.notify_input_event(InputEvent::Ime(ImeEvent::Composition(CompositionEvent {
                            state,
                            data,
                        })));
                    }
                }
                return;
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                for tab in &self.tabs {
                    tab.webview.set_hidpi_scale_factor(Scale::new(*scale_factor as f32));
                }
            }
            _ => {}
        }
        let _ = self.egui.on_window_event(&self.window, &event);
    }

    fn shortcut(&mut self, event: &KeyEvent, webview: Option<&WebView>) -> bool {
        let main = if cfg!(target_os = "macos") { Modifiers::META } else { Modifiers::CONTROL };
        let WinitKey::Character(c) = &event.logical_key else { return false };
        if !self.modifiers.contains(main) {
            return false;
        }
        let edit = |action| {
            if let Some(webview) = webview.filter(|_| self.page_focused) {
                webview.notify_input_event(InputEvent::EditingAction(action));
                return true;
            }
            false
        };
        match c.as_str() {
            "c" => return edit(ClipboardAction::Copy),
            "x" => return edit(ClipboardAction::Cut),
            "v" => return edit(ClipboardAction::Paste),
            "l" => {
                self.shell.focus_location = true;
                self.page_focused = false;
            }
            "t" => self.shell.cmds.push(Cmd::NewTab),
            "w" => self.shell.cmds.push(Cmd::Close(self.shell.active)),
            "r" => self.shell.cmds.push(Cmd::Reload),
            _ => return false,
        }
        true
    }
}

fn page_key(event: &KeyEvent) -> Option<Key> {
    let named = match &event.logical_key {
        WinitKey::Character(c) => return Some(Key::Character(c.to_string())),
        WinitKey::Named(named) => named,
        _ => return None,
    };
    Some(Key::Named(match named {
        WinitNamed::Space => return Some(Key::Character(" ".into())),
        WinitNamed::Enter => NamedKey::Enter,
        WinitNamed::Tab => NamedKey::Tab,
        WinitNamed::Backspace => NamedKey::Backspace,
        WinitNamed::Delete => NamedKey::Delete,
        WinitNamed::Escape => NamedKey::Escape,
        WinitNamed::ArrowUp => NamedKey::ArrowUp,
        WinitNamed::ArrowDown => NamedKey::ArrowDown,
        WinitNamed::ArrowLeft => NamedKey::ArrowLeft,
        WinitNamed::ArrowRight => NamedKey::ArrowRight,
        WinitNamed::Home => NamedKey::Home,
        WinitNamed::End => NamedKey::End,
        WinitNamed::PageUp => NamedKey::PageUp,
        WinitNamed::PageDown => NamedKey::PageDown,
        _ => return None,
    }))
}

/// A message from macOS, for when 9Flow is not in front. Only fixed words: a flow's or website's could mislead there.
fn notify(text: &str) {
    let text = &lang::said(text);
    if cfg!(target_os = "macos") {
        let script = "on run argv\ndisplay notification (item 1 of argv) with title \"9Flow\"\nend run";
        // Without it the window still shows the same.
        let _ = std::process::Command::new("/usr/bin/osascript").args(["-e", script, text]).spawn();
    }
}

/// With the program the person uses for such a file or page.
fn open_outside(what: impl AsRef<std::ffi::OsStr>) -> Result<(), String> {
    let what = what.as_ref();
    let opener = if cfg!(target_os = "macos") { "open" } else { "explorer" };
    let opened = std::process::Command::new(opener).arg(what).spawn();
    opened.map(drop).map_err(|e| format!("Could not open {}: {e}", what.display()))
}

pub fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

/// A website's icon, for its tab.
fn icon(ctx: &egui::Context, image: &servo::Image) -> Option<egui::TextureHandle> {
    let size = [image.width as usize, image.height as usize];
    // The website chooses the size, and a picture larger than the graphics card takes would end 9Flow.
    if size[0].max(size[1]) > 512 {
        return None;
    }
    let rgba: Vec<u8> = match image.format {
        servo::PixelFormat::RGBA8 => image.data().to_vec(),
        servo::PixelFormat::BGRA8 => {
            image.data().as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect()
        }
        servo::PixelFormat::RGB8 => {
            image.data().as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect()
        }
        _ => return None,
    };
    if rgba.len() != size[0] * size[1] * 4 || rgba.is_empty() {
        return None;
    }
    let image = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
    let options = egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
    Some(ctx.load_texture("site", image, options))
}

/// Address bar text: an address if it looks like one, else a search.
fn address(text: &str) -> Url {
    let text = text.trim();
    if let Ok(url) = crate::web_url(text) {
        return url;
    }
    if !text.contains(' ')
        && (text.contains('.') || text.starts_with("localhost"))
        && let Ok(url) = Url::parse(&format!("https://{text}"))
    {
        return url;
    }
    Url::parse_with_params("https://duckduckgo.com/html/", [("q", text)]).expect("fixed address")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_bar_tells_addresses_from_searches() {
        assert_eq!(address("example.com").as_str(), "https://example.com/");
        assert_eq!(address("http://a.com/x").as_str(), "http://a.com/x");
        assert!(address("quán bar quận 1").as_str().starts_with("https://duckduckgo.com/html/?q="));
        assert!(address("file:///etc/passwd").as_str().starts_with("https://duckduckgo.com/"));
    }
}
