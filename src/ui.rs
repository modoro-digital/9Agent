//! What is around the page: the panel beside it, and the agents' cursors over it. The top of the window is in `bar.rs`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use chrono::{Local, Weekday};
use egui::{
    Align, Color32, Frame, Layout, Margin, Panel, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, Ui, Vec2,
    WidgetInfo, WidgetType,
};

use crate::agent::Provider;
use crate::approvals::Approvals;
use crate::bar;
use crate::bots::Bots;
use crate::bots_ui;
use crate::chat::{self, Chat};
use crate::editor::{self, Editor};
use crate::editor_ui;
use crate::flow::{self, Flow, Kind};
use crate::history;
use crate::history_ui;
use crate::home;
use crate::limits::{Access, Permissions};
use crate::look::{self, AGENTS, Icon};
use crate::mcp::Question;
use crate::motion::{Motion, SPEED_MAX, SPEED_MIN, Style};
use crate::schedule::{self, Schedule};
use crate::send_ui;
use crate::settings::Settings;
use crate::share_ui;
use crate::tab::{State, Tab};
use crate::teach::Teach;

pub enum Cmd {
    Go(String),
    Back,
    Forward,
    Reload,
    NewTab,
    Select(u64),
    Close(u64),
    Run(Flow),
    /// To the agent in the chat, about the page in front.
    Say(String),
    RepeatLesson,
    SaveLesson,
    SaveApprovals(PathBuf, Approvals),
    /// `None` takes the flow off its schedule.
    Schedule(PathBuf, Option<Schedule>),
    /// What the person chose for the whole app, for the next start.
    SaveSettingsOfApp(Settings),
    #[cfg(target_os = "macos")]
    StartAtLogin(bool),
    SaveSettings(PathBuf, flow::Settings),
    Edit(editor::Cmd),
    Send(send_ui::Cmd),
    Share(share_ui::Cmd),
    Bots(bots_ui::Cmd),
    /// The person chose an option of a question from an agent outside.
    Reply(usize, usize),
    #[cfg(target_os = "macos")]
    SaveKey,
    #[cfg(target_os = "macos")]
    ForgetKey,
    Answer(u64, bool),
    /// Yes, and from now on without asking in this flow.
    AllowAlways(u64),
    Stop(u64),
    OpenReport(PathBuf),
}

/// What the panel beside the page shows.
#[derive(Clone, Copy, PartialEq)]
pub enum Side {
    Flows,
    Bot,
    Settings,
}

pub struct Shell {
    /// `None` leaves all the room to the page.
    pub side: Option<Side>,
    /// The flow whose settings are open.
    pub detail: Option<PathBuf>,
    pub grip: bar::Grip,
    /// Whether macOS's own are on the strip of tabs. Not in full screen.
    pub window_buttons: bool,
    /// What is typed on the page of a new tab.
    pub home_text: String,
    pub location: String,
    pub editing: bool,
    pub focus_location: bool,
    /// Show every agent's page at once.
    pub grid: bool,
    /// The list of earlier runs, in the place of the page.
    pub history: Option<history_ui::View>,
    pub active: u64,
    pub key: String,
    /// What came of saving or removing the key.
    pub key_note: String,
    pub model: String,
    pub provider: Provider,
    /// Empty means the one Codex picks.
    pub gpt_model: String,
    pub flows: Vec<(PathBuf, Result<Flow, String>)>,
    pub notice: Option<String>,
    /// As last saved, or as it was at the start.
    pub settings: Settings,
    #[cfg(target_os = "macos")]
    pub at_login: bool,
    pub schedules: schedule::All,
    /// Earlier runs, oldest first.
    pub runs: Vec<history::Run>,
    pub send: send_ui::Form,
    pub desk: share_ui::Desk,
    /// Or why they cannot be read, and then no flow runs.
    pub bots: Result<Bots, String>,
    /// The id of the bot of the tab in front.
    pub bot: String,
    pub bot_form: bots_ui::Form,
    pub editor: Option<Editor>,
    /// Whether the editor stands where the page is otherwise. A draft stays while it does not.
    pub editing_flow: bool,
    pub questions: Vec<Question>,
    pub teach: Teach,
    pub chat: Chat,
    pub cmds: Vec<Cmd>,
}

/// Draws one frame and returns where the active page is, in points. `None` in the grid view.
pub fn draw(ui: &mut Ui, shell: &mut Shell, tabs: &[Tab]) -> Option<Rect> {
    bar::tabs(ui, shell, tabs);
    if shell.editing_flow {
        bar::notes(ui, shell, tabs);
        editor_ui::draw(ui, shell);
        return None;
    }
    bar::toolbar(ui, shell, tabs);
    bar::notes(ui, shell, tabs);
    if let Some(side) = shell.side {
        let frame = Frame::new().fill(look::panel()).inner_margin(Margin { left: 16, right: 8, top: 12, bottom: 0 });
        Panel::right("side").exact_size(348.).frame(frame).show_inside(ui, |ui| panel(ui, shell, tabs, side));
    }

    let area = ui.available_rect_before_wrap();
    if let Some(mut view) = shell.history.take() {
        if history_ui::draw(ui, shell, tabs, &mut view) {
            shell.history = Some(view);
        }
        return None;
    }
    chat::draw(ui, shell, tabs, area);
    if !shell.grid {
        if let Some((ix, tab)) = tabs.iter().enumerate().find(|(_, t)| t.id == shell.active) {
            if tab.is_home() {
                home::draw(ui, shell, tabs, area);
                return None;
            }
            page(ui, tab, ix, area, false);
        }
        return Some(area);
    }
    ui.painter().rect_filled(area, 0., look::field());
    let cols = (tabs.len() as f32).sqrt().ceil().max(1.);
    let rows = (tabs.len() as f32 / cols).ceil().max(1.);
    let cell = Vec2::new(area.width() / cols, area.height() / rows);
    // Tiles keep the page's shape, so nothing is stretched.
    let scale = ((cell.x - 16.) / area.width()).min((cell.y - 38.) / area.height());
    for (ix, tab) in tabs.iter().enumerate() {
        let at =
            area.min + Vec2::new((ix as f32 % cols).floor() * cell.x + 8., (ix as f32 / cols).floor() * cell.y + 28.);
        let rect = Rect::from_min_size(at, area.size() * scale);
        ui.painter().text(
            at - Vec2::new(0., 4.),
            egui::Align2::LEFT_BOTTOM,
            titled(shell, tab, 40),
            egui::FontId::proportional(13.),
            look::ink(),
        );
        if tab.is_home() {
            home::tile(ui, rect);
        } else {
            page(ui, tab, ix, rect, true);
        }
        ui.painter().rect_stroke(rect, 0., Stroke::new(2.0_f32, AGENTS[ix % AGENTS.len()]), egui::StrokeKind::Outside);
        if ui.interact(rect, ui.id().with(tab.id), Sense::click()).clicked() {
            shell.cmds.push(Cmd::Select(tab.id));
        }
    }
    None
}

/// With the bot whose tab it is, once there is more than one.
fn titled(shell: &Shell, tab: &Tab, max: usize) -> String {
    let bot = shell.bots.as_ref().ok().filter(|b| b.all.len() > 1).and_then(|b| b.get(&tab.bot));
    match bot {
        Some(bot) => format!("{}: {}", short(&bot.name, 14), short(&tab.title(), max - 4)),
        None => short(&tab.title(), max),
    }
}

/// The buttons under a question about a step.
pub fn approval(ui: &mut Ui, tab: &Tab, cmds: &mut Vec<Cmd>) {
    ui.horizontal_wrapped(|ui| {
        for (text, yes) in [("Allow once", true), ("Don't allow", false)] {
            if ui.button(text).clicked() {
                cmds.push(Cmd::Answer(tab.id, yes));
            }
        }
        let saved = tab.agent.as_ref().is_some_and(|a| a.flow_file.is_some());
        let about = match &tab.offer {
            Some(step) if step.typed => "Whatever text it sends from this field on this site, in this flow only",
            _ => "This exact button on this site, in this flow only",
        };
        if saved && tab.offer.is_some() && ui.button("Always in this Flow").on_hover_text(about).clicked() {
            cmds.push(Cmd::AllowAlways(tab.id));
        }
    });
}

/// Returns whether the person settled on a new value.
fn motion(ui: &mut Ui, path: &std::path::Path, motion: &mut Motion) -> bool {
    ui.push_id(path, |ui| {
        ui.collapsing("Motion", |ui| {
            let mut set = false;
            ui.horizontal(|ui| {
                for (style, name, about) in [
                    (Style::Natural, "Natural", "Smooth, with pauses, easy to follow"),
                    (Style::Fast, "Fast", "Straight and quick"),
                ] {
                    set |= ui.selectable_value(&mut motion.style, style, name).on_hover_text(about).changed();
                }
            });
            let slider =
                egui::Slider::new(&mut motion.speed, SPEED_MIN..=SPEED_MAX).step_by(0.1).fixed_decimals(1).suffix("x");
            let slider = ui.add(slider.text("speed"));
            // Not at every point of a drag: each save writes the file.
            set | slider.drag_stopped() | (slider.changed() && !slider.dragged())
        })
        .body_returned
        .unwrap_or(false)
    })
    .inner
}

/// Two settings, one question for the person: what happens before a step such as buy or send.
/// Returns whether the one kept in the flow file changed.
fn asking(ui: &mut Ui, permissions: &mut Permissions, approvals: &mut Approvals) -> bool {
    let before = permissions.access;
    let mut choice = (before, approvals.never_ask && before != Access::Read);
    for (value, name, about) in [
        ((Access::Ask, false), "Ask me first", "Asks before steps such as buy, send or delete, and waits for you"),
        ((Access::Ask, true), "Never ask", "Does every step of this flow by itself, buying and sending included"),
        ((Access::Read, false), "Read only", "Refuses those steps, and typing outside search boxes"),
    ] {
        ui.radio_value(&mut choice, value, name).on_hover_text(about);
    }
    (permissions.access, approvals.never_ask) = choice;
    before != permissions.access
}

/// Returns whether it changed.
pub fn report_options(ui: &mut Ui, flow: &mut Flow) -> bool {
    let reads = flow.steps.iter().any(|s| s.kind == Kind::Read);
    let about = "Saves what the page looked like after every step, with what worked and what did not. For testing a \
                 website, or to show that it was done. The pictures stay on this computer, in the \"proofs\" folder.";
    // Flows of `[[agent]]` have no steps to show.
    let pictures = !flow.steps.is_empty()
        && look::check(ui, &mut flow.pictures, "Keep a picture of every step").on_hover_text(about).changed();
    if !reads {
        return pictures;
    }
    let about = "Puts the values it read into a table, with their sources, and uses no tokens for it. The AI still writes \
                 the report when a step read whole texts.";
    let mut changed = pictures
        | look::check(ui, &mut flow.plain_report, "Report as plain tables, without AI").on_hover_text(about).changed();
    if flow.plain_report {
        let about = "Leaves out what was the same the last time. If nothing is new, nothing is sent.";
        changed |= look::check(ui, &mut flow.only_changes, "Only what changed since the last run")
            .on_hover_text(about)
            .changed();
    }
    changed
}

/// A schedule being filled in.
#[derive(Clone)]
struct Draft {
    by_time: bool,
    at: String,
    every: u32,
    days: [bool; 7],
    show: bool,
}

const WEEK: [Weekday; 7] =
    [Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri, Weekday::Sat, Weekday::Sun];

impl Draft {
    fn of(schedule: Option<&Schedule>) -> Self {
        let days = schedule.map(|s| s.days.clone()).unwrap_or_default();
        Self {
            by_time: schedule.is_none_or(|s| s.every.is_none()),
            at: schedule.filter(|s| s.every.is_none()).map_or("09:00".into(), |s| s.at.join(", ")),
            every: schedule.and_then(|s| s.every).unwrap_or(60),
            days: WEEK.map(|d| days.is_empty() || days.contains(&d)),
            show: schedule.is_some_and(|s| s.show),
        }
    }

    fn done(&self) -> Schedule {
        let times = self.at.split([',', ' ']).filter(|t| !t.is_empty()).map(str::to_owned);
        let every_day = self.days == [true; 7];
        Schedule {
            at: if self.by_time { times.collect() } else { vec![] },
            every: (!self.by_time).then_some(self.every),
            days: WEEK.into_iter().zip(self.days).filter(|(_, on)| *on && !every_day).map(|(d, _)| d).collect(),
            paused: false,
            show: self.show,
            by: "you".into(),
            last: Local::now(),
        }
    }
}

/// Returns whether the setting kept in the flow file changed.
pub fn schedule(
    ui: &mut Ui,
    path: &std::path::Path,
    flow: &mut Flow,
    now: Option<&Schedule>,
    #[cfg(target_os = "macos")] at_login: bool,
    cmds: &mut Vec<Cmd>,
) -> bool {
    let title = match now {
        Some(s) if s.paused => "Schedule: paused".to_owned(),
        Some(s) => format!("Schedule: {}", s.words()),
        None => "Schedule".to_owned(),
    };
    let set = egui::CollapsingHeader::new(title).id_salt((path, "schedule")).show(ui, |ui| {
        if let Some(s) = now {
            let next = s.next(s.last).filter(|_| !s.paused).map(|t| t.format("Next: %a %d %b, %H:%M").to_string());
            ui.label(next.unwrap_or("It does not run while paused.".into()));
            if s.by != "you" {
                ui.colored_label(look::warn(), format!("Set by {}", short(&s.by, 40)));
            }
            ui.horizontal(|ui| {
                if ui.button(if s.paused { "Go on" } else { "Pause" }).clicked() {
                    // From now, so that what was missed meanwhile does not start at once.
                    let next = Schedule { paused: !s.paused, last: Local::now(), ..s.clone() };
                    cmds.push(Cmd::Schedule(path.to_owned(), Some(next)));
                }
                if ui.button("Remove").clicked() {
                    cmds.push(Cmd::Schedule(path.to_owned(), None));
                }
            });
        }
        let id = ui.id().with("draft");
        let mut draft: Draft = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| Draft::of(now));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut draft.by_time, true, "At");
            ui.selectable_value(&mut draft.by_time, false, "Every");
            if draft.by_time {
                ui.add(look::entry(&mut draft.at).hint_text("09:00, 17:30").desired_width(120.));
            } else {
                ui.add(egui::DragValue::new(&mut draft.every).range(5..=24 * 60).suffix(" min"));
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (day, on) in WEEK.iter().zip(&mut draft.days) {
                ui.toggle_value(on, day.to_string());
            }
        });
        ui.label("Before steps such as buy or send");
        let set = asking(ui, &mut flow.permissions, &mut flow.approvals);
        let about = "Otherwise it runs without a window, which opens only if something is wrong or you are needed";
        look::check(ui, &mut draft.show, "Show the window while it runs").on_hover_text(about);
        let schedule = draft.done();
        let problem = match draft.days {
            [false, false, false, false, false, false, false] => Err("Choose at least one day.".to_owned()),
            _ => schedule.check(),
        };
        if let Err(e) = &problem {
            ui.colored_label(look::warn(), e);
        }
        let name = if now.is_some() { "Change schedule" } else { "Schedule it" };
        if ui.add_enabled(problem.is_ok(), egui::Button::new(name)).clicked() {
            cmds.push(Cmd::Schedule(path.to_owned(), Some(schedule)));
            ui.data_mut(|d| d.remove::<Draft>(id));
        } else {
            ui.data_mut(|d| d.insert_temp(id, draft));
        }
        let when = "Runs while the computer is awake and 9Flow is on, with or without its window.";
        ui.label(RichText::new(when).size(12.).color(look::muted()));
        #[cfg(target_os = "macos")]
        if now.is_some() && !at_login && ui.button("Start 9Flow at login too").clicked() {
            cmds.push(Cmd::StartAtLogin(true));
        }
        set
    });
    set.body_returned.unwrap_or(false)
}

/// Returns whether the person settled on a new value.
fn permissions(ui: &mut Ui, path: &std::path::Path, permissions: &mut Permissions, approvals: &mut Approvals) -> bool {
    ui.push_id((path, "permissions"), |ui| {
        ui.collapsing("Permissions", |ui| {
            let mut set = false;
            set |= asking(ui, permissions, approvals);
            let mut gone = None;
            for (i, step) in approvals.allow.iter().enumerate() {
                ui.horizontal(|ui| {
                    let any = if step.typed { "any text in " } else { "" };
                    ui.label(format!("Always allowed: {any}{} on {}", short(&step.button, 24), step.site));
                    if ui.small_button("Remove").clicked() {
                        gone = Some(i);
                    }
                });
            }
            if let Some(i) = gone {
                approvals.allow.remove(i);
            }
            ui.label("Sites it may open");
            // Kept as typed until the person is done, or a space or comma could never be written.
            let id = ui.id().with("sites");
            let mut text = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| permissions.sites.join(", "));
            let field = ui.add(look::entry(&mut text).hint_text("Any public site").desired_width(f32::INFINITY));
            if field.lost_focus() {
                let words = text.split([',', ' ']).filter(|w| !w.is_empty());
                permissions.sites = words.map(str::to_lowercase).collect();
                ui.data_mut(|d| d.remove::<String>(id));
                set = true;
            } else if field.has_focus() {
                ui.data_mut(|d| d.insert_temp(id, text));
            }
            set
        })
        .body_returned
        .unwrap_or(false)
    })
    .inner
}

/// What one row says about a flow: what it does now, or how it went and when it runs again.
fn status(shell: &Shell, tab: Option<&Tab>, path: &Path) -> (String, Color32) {
    if let Some(agent) = tab.and_then(|t| t.agent.as_ref()) {
        return match &agent.state {
            State::NeedsPerson(_) | State::Approval(_) => ("Waits for you".into(), look::warn()),
            _ => (agent.log.last().cloned().unwrap_or("Starting".into()), look::link()),
        };
    }
    let file = std::path::absolute(path).unwrap_or(path.to_owned());
    let next = shell.schedules.get(&file).map(|s| match s.next(s.last).filter(|_| !s.paused) {
        Some(at) => format!(", next {}", when(at)),
        None => ", paused".into(),
    });
    let next = next.unwrap_or_default();
    match shell.runs.iter().rev().find(|r| r.flow == file) {
        Some(run) if run.error.is_none() => (format!("Worked {}{next}", when(run.started)), look::muted()),
        Some(run) if run.stopped() => (format!("Stopped {}{next}", when(run.started)), look::muted()),
        Some(run) => (format!("Failed {}{next}", when(run.started)), look::bad()),
        None => (format!("Not run yet{next}"), look::muted()),
    }
}

pub fn when(at: chrono::DateTime<Local>) -> String {
    let days = (at.date_naive() - Local::now().date_naive()).num_days();
    let time = at.format("%H:%M");
    match days {
        0 => format!("today at {time}"),
        1 => format!("tomorrow at {time}"),
        -1 => format!("yesterday at {time}"),
        _ => format!("{} at {time}", at.format("%-d %b")),
    }
}

/// Where this flow runs now.
pub fn running<'a>(tabs: &'a [Tab], path: &Path) -> Option<&'a Tab> {
    let here = |t: &&Tab| {
        t.agent
            .as_ref()
            .is_some_and(|a| a.flow_file.as_deref() == Some(path) && a.lane_of.is_none() && !a.state.is_over())
    };
    tabs.iter().find(here)
}

/// A flow in a list. Returns whether the person wants to see more of it.
pub fn flow_row(ui: &mut Ui, shell: &mut Shell, tabs: &[Tab], path: &Path, flow: &Flow, open: bool) -> bool {
    let tab = running(tabs, path);
    let (mut about, mut color) = status(shell, tab, path);
    if let (Some(maker), None) = (&flow.maker, tab) {
        // Beside the button that runs it, because the person may not have read it yet.
        (about, color) = (format!("Made by {}. {about}", short(maker, 24)), look::warn());
    }
    let (rect, row) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 50.), Sense::click());
    row.widget_info(|| WidgetInfo::selected(WidgetType::CollapsingHeader, true, open, &flow.name));
    if row.hovered() {
        ui.painter().rect_filled(rect, 10., look::raised().gamma_multiply(0.55));
    }
    let round = Rect::from_center_size(Pos2::new(rect.left() + 23., rect.center().y), Vec2::splat(30.));
    if look::play_button(&mut look::at(ui, round), tab.is_some()).clicked() {
        shell.cmds.push(match tab {
            Some(tab) => Cmd::Stop(tab.id),
            None => Cmd::Run(flow.clone()),
        });
    }
    let (left, width) = (round.right() + 12., rect.right() - round.right() - 42.);
    let middle = rect.center().y;
    look::line_of_text(ui, Pos2::new(left, middle - 9.), width, &flow.name, look::bold(13.5), look::ink());
    look::line_of_text(ui, Pos2::new(left, middle + 9.), width, &about, egui::FontId::proportional(12.), color);
    let icon = if open { Icon::Down } else { Icon::Right };
    icon.paint(ui.painter(), Pos2::new(rect.right() - 16., middle), 15., look::muted());
    row.clicked()
}

fn panel(ui: &mut Ui, shell: &mut Shell, tabs: &[Tab], side: Side) {
    let bot = shell.bots.as_ref().ok().filter(|b| b.all.len() > 1).and_then(|b| b.get(&shell.bot));
    let name = match side {
        Side::Flows => bot.map_or("Flows".into(), |b| format!("Flows of {}", b.name)),
        Side::Bot => bot.map_or("Bot".into(), |b| b.name.clone()),
        Side::Settings => "Settings".into(),
    };
    ui.horizontal(|ui| {
        ui.label(look::title(short(&name, 34), 16.));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if look::icon_button(ui, Icon::Close, 26., false, "Close the panel").clicked() {
                shell.side = None;
            }
        });
    });
    ui.add_space(4.);
    if let Err(e) = &shell.bots {
        ui.colored_label(look::bad(), format!("The bots cannot be read, so no flow runs. {e}"));
    }
    if side == Side::Flows {
        let foot = Frame::new().inner_margin(Margin { top: 10, bottom: 12, right: 8, left: 0 });
        Panel::bottom("side foot").frame(foot).show_inside(ui, |ui| new_flow(ui, shell));
    }
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.set_max_width(ui.available_width() - 8.);
        match side {
            Side::Flows => flows(ui, shell, tabs),
            Side::Settings => settings(ui, shell),
            Side::Bot => {
                let mut asked = vec![];
                if let Ok(bots) = &shell.bots {
                    bots_ui::section(ui, bots, &shell.bot, &mut shell.bot_form, &mut asked);
                }
                shell.cmds.extend(asked.into_iter().map(Cmd::Bots));
            }
        }
        ui.add_space(12.);
    });
}

fn new_flow(ui: &mut Ui, shell: &mut Shell) {
    ui.horizontal(|ui| {
        if ui.add(look::primary("Teach a new flow")).clicked() {
            shell.chat.teach();
        }
        if ui.button("Build by hand").clicked() {
            shell.cmds.push(Cmd::Edit(editor::Cmd::Open(None)));
        }
    });
}

fn flows(ui: &mut Ui, shell: &mut Shell, tabs: &[Tab]) {
    let mut asked = vec![];
    let mut any = false;
    // Out of the shell while its rows are drawn, which also need the rest of it.
    let mut all = std::mem::take(&mut shell.flows);
    for (path, flow) in &mut all {
        if shell.bots.as_ref().is_ok_and(|b| b.of(path).id != shell.bot) {
            continue;
        }
        any = true;
        match flow {
            Ok(flow) => {
                let open = shell.detail.as_ref() == Some(path);
                if flow_row(ui, shell, tabs, path, flow, open) {
                    shell.detail = (!open).then(|| path.clone());
                }
                let mut shares = vec![];
                // Seen without looking for them, because the flow does not run without.
                if open || flow.inputs.iter().any(|i| !flow.values.contains_key(i)) {
                    share_ui::inputs(ui, path, flow, &mut shares);
                }
                if open {
                    details(ui, shell, path, flow, &mut asked, &mut shares);
                    ui.add_space(6.);
                }
                shell.cmds.extend(shares.into_iter().map(Cmd::Share));
            }
            Err(e) => drop(ui.colored_label(look::bad(), format!("{}: {e}", path.display()))),
        }
    }
    shell.flows = all;
    shell.cmds.extend(asked.into_iter().map(Cmd::Bots));
    if !any {
        let several = shell.bots.as_ref().is_ok_and(|b| b.all.len() > 1);
        ui.label(look::small(if several {
            "None yet. Teach one here, or choose another bot and hand one of its flows over."
        } else {
            "None yet. Open a website and tell 9Flow what to do there."
        }));
    }
    let mut shares = vec![];
    ui.add_space(6.);
    share_ui::take(ui, &mut shell.desk, &mut shares);
    shell.cmds.extend(shares.into_iter().map(Cmd::Share));
    let mut heading = Some("In open tabs");
    for (ix, tab) in tabs.iter().enumerate().filter(|(_, t)| t.agent.is_some()) {
        if let Some(heading) = heading.take() {
            ui.add_space(10.);
            ui.label(look::title(heading, 14.));
        }
        at_work(ui, shell, tab, ix);
    }
}

fn details(
    ui: &mut Ui,
    shell: &mut Shell,
    path: &Path,
    flow: &mut Flow,
    asked: &mut Vec<bots_ui::Cmd>,
    shares: &mut Vec<share_ui::Cmd>,
) {
    let file = std::path::absolute(path).unwrap_or(path.to_owned());
    let runs: Vec<_> = shell.runs.iter().filter(|r| r.flow == file).collect();
    if let Some(line) = history::summary(&runs) {
        ui.label(look::small(line));
        if ui.link("See every run").clicked() {
            shell.history = Some(history_ui::View::of(&file));
        }
    }
    if let Some(maker) = &flow.maker {
        ui.colored_label(look::warn(), format!("Made by {}", short(maker, 40)));
    }
    if !flow.steps.is_empty() && ui.button("Edit the steps").clicked() {
        shell.cmds.push(Cmd::Edit(editor::Cmd::Open(Some(path.to_owned()))));
    }
    if let Ok(bots) = &shell.bots {
        bots_ui::owner(ui, bots, path, asked);
    }
    let approvals = flow.approvals.clone();
    if schedule(
        ui,
        path,
        flow,
        shell.schedules.get(&file),
        #[cfg(target_os = "macos")]
        shell.at_login,
        &mut shell.cmds,
    ) | report_options(ui, flow)
        | motion(ui, path, &mut flow.motion)
        | permissions(ui, path, &mut flow.permissions, &mut flow.approvals)
    {
        shell.cmds.push(Cmd::SaveSettings(path.to_owned(), flow.settings()));
    }
    let mut sends = vec![];
    send_ui::section(ui, path, flow, &mut shell.send, &mut sends);
    shell.cmds.extend(sends.into_iter().map(Cmd::Send));
    share_ui::give(ui, path, flow, &mut shell.desk, shares);
    if approvals != flow.approvals {
        shell.cmds.push(Cmd::SaveApprovals(path.to_owned(), flow.approvals.clone()));
    }
}

fn settings(ui: &mut Ui, shell: &mut Shell) {
    ui.label(look::title("AI model", 14.));
    ui.horizontal(|ui| {
        ui.selectable_value(&mut shell.provider, Provider::Codex, "GPT");
        ui.selectable_value(&mut shell.provider, Provider::Claude, "Claude");
    });
    match shell.provider {
        Provider::Codex => {
            ui.label("Uses your ChatGPT plan through the Codex CLI. No API key needed.");
            ui.label("Model");
            let hint = "Codex's own choice";
            ui.add(look::entry(&mut shell.gpt_model).hint_text(hint).desired_width(f32::INFINITY));
        }
        Provider::Claude => {
            ui.label("Claude API key, kept until you quit");
            let field = look::entry(&mut shell.key).password(true).desired_width(f32::INFINITY);
            #[cfg(target_os = "macos")]
            {
                ui.add(field.hint_text("Empty uses the saved key"));
                ui.horizontal(|ui| {
                    let typed = !shell.key.trim().is_empty();
                    if ui.add_enabled(typed, egui::Button::new("Save in Keychain")).clicked() {
                        shell.cmds.push(Cmd::SaveKey);
                    }
                    if ui.button("Remove saved key").clicked() {
                        shell.cmds.push(Cmd::ForgetKey);
                    }
                });
                if !shell.key_note.is_empty() {
                    ui.colored_label(look::muted(), &shell.key_note);
                }
            }
            #[cfg(not(target_os = "macos"))]
            ui.add(field);
            ui.label("Model");
            ui.add(look::entry(&mut shell.model).desired_width(f32::INFINITY));
        }
    }
    let mut let_sleep = shell.settings.let_sleep;
    let mut page_gap = shell.settings.page_gap;
    let mut keep_runs = shell.settings.keep_runs;
    let mut block_ads = shell.settings.block_ads;
    let (mut agents_always, mut agents_schedule) = (shell.settings.agents_always, shell.settings.agents_schedule);
    ui.add_space(14.);
    ui.label(look::title("On this computer", 14.));
    #[cfg(target_os = "macos")]
    {
        let about = "Otherwise 9Flow asks you the first time each one comes, every time 9Flow starts";
        look::check(ui, &mut agents_always, "Let agents on this computer in without asking").on_hover_text(about);
        let about = "Only flows that worked in a test since their last change";
        look::check(ui, &mut agents_schedule, "Let them schedule flows without asking").on_hover_text(about);
        let mut on = shell.at_login;
        let about = "9Flow starts with the computer, without a window, so that scheduled flows run";
        if look::check(ui, &mut on, "Start at login").on_hover_text(about).changed() {
            shell.cmds.push(Cmd::StartAtLogin(on));
        }
        let mut awake = !let_sleep;
        let about = "Only while one runs. Closing the lid still puts a laptop to sleep.";
        look::check(ui, &mut awake, "Keep the computer awake while a flow runs").on_hover_text(about);
        let_sleep = !awake;
        let about = "Pages load faster. Uses the lists of easylist.to, which 9Flow gets from there every four days. Turn it \
                     off if a site does not work.";
        look::check(ui, &mut block_ads, "Block ads and trackers").on_hover_text(about);
        let mut gap = shell.settings.page_gap();
        let about =
            "Counted for each site, over all tabs. More is kinder to the site, and it is less likely to turn you away.";
        ui.horizontal(|ui| {
            let field = egui::DragValue::new(&mut gap).range(0..=60).suffix(" s");
            if ui.add(field).on_hover_text(about).changed() {
                page_gap = Some(gap);
            }
            ui.label("between pages of one site");
        });
        let mut keep = shell.settings.keep_runs();
        let about = "Older runs and their pictures are deleted, at the start and once a day. Reports stay. So does the last run of \
                     each flow that worked, because the next one may build on it.";
        ui.horizontal(|ui| {
            ui.label("Keep the history for");
            let name = |days: u32| if days == 0 { "ever".into() } else { format!("{days} days") };
            egui::ComboBox::from_id_salt("keep runs").selected_text(name(keep)).show_ui(ui, |ui| {
                for days in [7, 30, 90, 365, 0] {
                    if ui.selectable_value(&mut keep, days, name(days)).changed() {
                        keep_runs = Some(days);
                    }
                }
            });
        })
        .response
        .on_hover_text(about);
    }
    let chosen = Settings {
        provider: Some(shell.provider),
        claude_model: shell.model.trim().into(),
        gpt_model: shell.gpt_model.trim().into(),
        let_sleep,
        agents_always,
        agents_schedule,
        page_gap,
        block_ads,
        keep_runs,
    };
    if chosen != shell.settings {
        shell.cmds.push(Cmd::SaveSettingsOfApp(chosen));
    }
}

/// What an agent does or did in one tab.
fn at_work(ui: &mut Ui, shell: &mut Shell, tab: &Tab, ix: usize) {
    let Some(agent) = &tab.agent else { return };
    Frame::new().fill(look::field()).corner_radius(12).inner_margin(12).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.), Sense::hover());
            Icon::Cursor.paint(ui.painter(), rect.center(), 16., AGENTS[ix % AGENTS.len()]);
            if ui.link(RichText::new(&agent.name).font(look::bold(13.))).on_hover_text("Show the tab").clicked() {
                shell.cmds.push(Cmd::Select(tab.id));
            }
            if !agent.state.is_over() && ui.small_button("Stop").clicked() {
                shell.cmds.push(Cmd::Stop(tab.id));
            }
        });
        match &agent.state {
            State::Working => drop(ui.colored_label(look::muted(), "Working")),
            State::Stopped => drop(ui.colored_label(look::muted(), "Stopped")),
            State::Failed(e) => drop(ui.colored_label(look::bad(), e)),
            State::Done(None) => drop(ui.colored_label(look::good(), "Done")),
            State::Done(Some(path)) => {
                ui.colored_label(look::good(), "Report saved");
                if ui.button("Open report").clicked() {
                    shell.cmds.push(Cmd::OpenReport(path.clone()));
                }
            }
            State::NeedsPerson(request) => {
                ui.colored_label(look::warn(), request);
                if ui.button("Continue").clicked() {
                    shell.cmds.push(Cmd::Answer(tab.id, true));
                }
            }
            State::Approval(request) => {
                ui.colored_label(look::warn(), request);
                approval(ui, tab, &mut shell.cmds);
            }
        }
        if let Some(cost) = &agent.cost {
            ui.label(RichText::new(cost).size(12.));
        }
        if let Some(path) = &agent.proof
            && ui.button("See every step").clicked()
        {
            shell.cmds.push(Cmd::OpenReport(path.clone()));
        }
        for line in agent.log.iter().rev().take(5).rev() {
            ui.label(RichText::new(short(line, 90)).size(12.).color(look::muted()));
        }
    });
}

fn page(ui: &Ui, tab: &Tab, ix: usize, rect: Rect, small: bool) {
    let small = small.then(|| tab.small.as_ref().and_then(|(c, _)| c.render_to_parent_callback()));
    let blit = match small {
        Some(blit) => Arc::new(Mutex::new(blit)),
        None => tab.screen.blit(),
    };
    ui.painter().add(egui::PaintCallback {
        rect,
        callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
            let v = info.viewport_in_pixels();
            let blit = blit.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(blit) = &*blit else { return };
            blit(
                painter.gl(),
                euclid::Rect::new(
                    euclid::Point2D::new(v.left_px, v.from_bottom_px),
                    euclid::Size2D::new(v.width_px, v.height_px),
                ),
            );
        })),
    });
    let Some(agent) = &tab.agent else { return };
    if matches!(agent.state, State::Done(_) | State::Failed(_) | State::Stopped) {
        return;
    }
    let size = tab.screen.size();
    let at = rect.min
        + Vec2::new(tab.cursor.x / size.width as f32 * rect.width(), tab.cursor.y / size.height as f32 * rect.height());
    cursor(ui, at, AGENTS[ix % AGENTS.len()], &agent.name, tab.clicked.map(|t| t.elapsed().as_secs_f32() / 0.6));
}

fn cursor(ui: &Ui, at: Pos2, color: Color32, name: &str, click: Option<f32>) {
    let p = ui.painter();
    if let Some(t) = click.filter(|t| *t < 1.) {
        p.circle_stroke(at, 6. + 24. * t, Stroke::new(3.0_f32, color.gamma_multiply(1. - t)));
    }
    let arrow = vec![at, at + Vec2::new(5., 20.), at + Vec2::new(17., 13.)];
    p.add(egui::Shape::convex_polygon(arrow, color, Stroke::new(2.0_f32, Color32::WHITE)));
    let text = p.layout_no_wrap(name.to_owned(), egui::FontId::proportional(13.), Color32::WHITE);
    let label = Rect::from_min_size(at + Vec2::new(16., 18.), text.size() + Vec2::new(14., 6.));
    p.rect_filled(label, 9., color);
    p.galley(label.min + Vec2::new(7., 3.), text, Color32::WHITE);
}

pub fn short(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    text.chars().take(max - 1).chain(['…']).collect()
}
