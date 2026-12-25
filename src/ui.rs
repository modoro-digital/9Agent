//! Toolbar, tab strip, agent panel, and the agents' cursors over the pages.

use std::path::PathBuf;
use std::sync::Arc;

use chrono::{Local, Weekday};
use egui::{
    Color32, CornerRadius, Frame, Key, Margin, Panel, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui,
    Vec2,
};
use servo::LoadStatus;

use crate::agent::Provider;
use crate::approvals::Approvals;
use crate::bots::Bots;
use crate::bots_ui;
use crate::chat::{self, Chat};
use crate::editor::{self, Editor};
use crate::editor_ui;
use crate::flow::{self, Flow, Kind};
use crate::history;
use crate::limits::{Access, Permissions};
use crate::mcp::Question;
use crate::motion::{Motion, SPEED_MAX, SPEED_MIN, Style};
use crate::schedule::{self, Schedule};
use crate::send_ui;
use crate::settings::Settings;
use crate::share_ui;
use crate::tab::{State, Tab};
use crate::teach::Teach;

// Violet to blue, on a near-black navy.
pub const BG: Color32 = Color32::from_rgb(13, 12, 34);
pub const PANEL: Color32 = Color32::from_rgb(22, 20, 54);
pub const RAISED: Color32 = Color32::from_rgb(40, 36, 92);
pub const VIOLET: Color32 = Color32::from_rgb(124, 92, 255);
pub const BLUE: Color32 = Color32::from_rgb(64, 132, 255);
pub const TEXT: Color32 = Color32::from_rgb(232, 232, 250);
pub const MUTED: Color32 = Color32::from_rgb(160, 158, 200);
pub const WARN: Color32 = Color32::from_rgb(255, 196, 92);
pub const GOOD: Color32 = Color32::from_rgb(92, 224, 170);
pub const BAD: Color32 = Color32::from_rgb(255, 122, 140);
/// Told apart by hue, all within violet to cyan.
pub const AGENTS: [Color32; 5] =
    [VIOLET, BLUE, Color32::from_rgb(214, 92, 255), Color32::from_rgb(48, 190, 240), Color32::from_rgb(104, 88, 200)];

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

pub struct Shell {
    pub location: String,
    pub editing: bool,
    pub focus_location: bool,
    /// Show every agent's page at once.
    pub grid: bool,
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

pub fn style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    // egui's own font lacks Vietnamese letters.
    for path in ["/System/Library/Fonts/Supplemental/Arial.ttf", r"C:\Windows\Fonts\segoeui.ttf"] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert("system".into(), Arc::new(egui::FontData::from_owned(bytes)));
            fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "system".into());
            break;
        }
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = Vec2::new(8., 6.);
        s.spacing.button_padding = Vec2::new(10., 5.);
        let v = &mut s.visuals;
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.extreme_bg_color = BG;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = VIOLET;
        for (w, fill) in
            [(&mut v.widgets.inactive, RAISED), (&mut v.widgets.hovered, VIOLET), (&mut v.widgets.active, BLUE)]
        {
            w.weak_bg_fill = fill;
            w.bg_fill = fill;
            w.corner_radius = CornerRadius::same(8);
        }
    });
}

/// Draws one frame and returns where the active page is, in points. `None` in the grid view.
pub fn draw(ui: &mut Ui, shell: &mut Shell, tabs: &[Tab]) -> Option<Rect> {
    let bar = Frame::new().fill(PANEL).inner_margin(Margin::symmetric(10, 7));
    Panel::top("tabs").frame(bar).show_inside(ui, |ui| tab_strip(ui, shell, tabs));
    if shell.editing_flow {
        editor_ui::draw(ui, shell, tabs);
        return None;
    }
    Panel::top("toolbar").frame(bar).show_inside(ui, |ui| toolbar(ui, shell, tabs));
    Panel::right("agents").exact_size(300.).frame(bar).show_inside(ui, |ui| agent_panel(ui, shell, tabs));

    let area = ui.available_rect_before_wrap();
    chat::draw(ui, shell, tabs, area);
    if !shell.grid {
        if let Some((ix, tab)) = tabs.iter().enumerate().find(|(_, t)| t.id == shell.active) {
            page(ui, tab, ix, area, false);
        }
        return Some(area);
    }
    ui.painter().rect_filled(area, 0., BG);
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
            TEXT,
        );
        page(ui, tab, ix, rect, true);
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

fn tab_strip(ui: &mut Ui, shell: &mut Shell, tabs: &[Tab]) {
    ScrollArea::horizontal().show(ui, |ui| {
        ui.horizontal(|ui| {
            for (ix, tab) in tabs.iter().enumerate() {
                let on = tab.id == shell.active && !shell.grid && !shell.editing_flow;
                let dot = if tab.agent.is_some() { "● " } else { "" };
                let title = format!("{dot}{}", titled(shell, tab, 22));
                let title = RichText::new(title).color(if on { TEXT } else { MUTED });
                let edge = if tab.agent.is_some() { AGENTS[ix % AGENTS.len()] } else { Color32::TRANSPARENT };
                let button =
                    egui::Button::new(title).fill(if on { RAISED } else { BG }).stroke(Stroke::new(1.5_f32, edge));
                if ui.add(button).clicked() {
                    shell.cmds.push(Cmd::Select(tab.id));
                }
                if ui.small_button("×").on_hover_text("Close tab").clicked() {
                    shell.cmds.push(Cmd::Close(tab.id));
                }
            }
            if ui.button("+").on_hover_text("New tab").clicked() {
                shell.cmds.push(Cmd::NewTab);
            }
            if ui.selectable_label(shell.grid && !shell.editing_flow, "All tabs").clicked() {
                shell.grid = !shell.grid || shell.editing_flow;
                shell.editing_flow = false;
            }
        });
    });
}

fn toolbar(ui: &mut Ui, shell: &mut Shell, tabs: &[Tab]) {
    let Some(tab) = tabs.iter().find(|t| t.id == shell.active) else { return };
    if !shell.editing {
        shell.location = tab.webview.url().map(|u| u.to_string()).unwrap_or_default();
    }
    ui.horizontal(|ui| {
        if ui.add_enabled(tab.webview.can_go_back(), egui::Button::new("<")).clicked() {
            shell.cmds.push(Cmd::Back);
        }
        if ui.add_enabled(tab.webview.can_go_forward(), egui::Button::new(">")).clicked() {
            shell.cmds.push(Cmd::Forward);
        }
        let loading = tab.webview.load_status() != LoadStatus::Complete;
        if ui.button(if loading { "Loading" } else { "Reload" }).clicked() {
            shell.cmds.push(Cmd::Reload);
        }
        let field = ui.add(
            TextEdit::singleline(&mut shell.location)
                .hint_text("Search or enter an address")
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(12, 6)),
        );
        if std::mem::take(&mut shell.focus_location) {
            field.request_focus();
        }
        shell.editing = field.has_focus();
        if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            shell.cmds.push(Cmd::Go(shell.location.clone()));
        }
    });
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
        && ui.checkbox(&mut flow.pictures, "Keep a picture of every step").on_hover_text(about).changed();
    if !reads {
        return pictures;
    }
    let about = "Puts the values it read into a table, with their sources, and uses no tokens for it. The AI still writes \
                 the report when a step read whole texts.";
    let mut changed = pictures
        | ui.checkbox(&mut flow.plain_report, "Report as plain tables, without AI").on_hover_text(about).changed();
    if flow.plain_report {
        let about = "Leaves out what was the same the last time. If nothing is new, nothing is sent.";
        changed |=
            ui.checkbox(&mut flow.only_changes, "Only what changed since the last run").on_hover_text(about).changed();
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
                ui.colored_label(WARN, format!("Set by {}", short(&s.by, 40)));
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
                ui.add(TextEdit::singleline(&mut draft.at).hint_text("09:00, 17:30").desired_width(120.));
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
        ui.checkbox(&mut draft.show, "Show the window while it runs").on_hover_text(about);
        let schedule = draft.done();
        let problem = match draft.days {
            [false, false, false, false, false, false, false] => Err("Choose at least one day.".to_owned()),
            _ => schedule.check(),
        };
        if let Err(e) = &problem {
            ui.colored_label(WARN, e);
        }
        let name = if now.is_some() { "Change schedule" } else { "Schedule it" };
        if ui.add_enabled(problem.is_ok(), egui::Button::new(name)).clicked() {
            cmds.push(Cmd::Schedule(path.to_owned(), Some(schedule)));
            ui.data_mut(|d| d.remove::<Draft>(id));
        } else {
            ui.data_mut(|d| d.insert_temp(id, draft));
        }
        let when = "Runs while the computer is awake and 9Flow is on, with or without its window.";
        ui.label(RichText::new(when).size(12.).color(MUTED));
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
            let field =
                ui.add(TextEdit::singleline(&mut text).hint_text("Any public site").desired_width(f32::INFINITY));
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

fn agent_panel(ui: &mut Ui, shell: &mut Shell, tabs: &[Tab]) {
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.label(RichText::new("9Flow").size(20.).strong().color(VIOLET));
        if let Some(notice) = &shell.notice {
            ui.colored_label(BAD, notice);
        }
        ui.add_space(4.);
        // An agent that has given up needs no answer.
        shell.questions.retain(|q| !q.reply.is_closed());
        for (ix, question) in shell.questions.iter().enumerate() {
            Frame::new().fill(BG).stroke(Stroke::new(1.0_f32, WARN)).corner_radius(8).inner_margin(10).show(ui, |ui| {
                ui.label(RichText::new(&question.text).strong());
                for (n, option) in question.options.iter().enumerate() {
                    if ui.button(*option).clicked() {
                        shell.cmds.push(Cmd::Reply(ix, n));
                    }
                }
            });
        }
        let mut asked = vec![];
        match &shell.bots {
            Ok(bots) => bots_ui::section(ui, bots, &shell.bot, &mut shell.bot_form, &mut asked),
            Err(e) => drop(ui.colored_label(BAD, format!("The bots cannot be read, so no flow runs. {e}"))),
        }
        ui.separator();
        ui.label(RichText::new("Flows").strong());
        for (path, flow) in &mut shell.flows {
            if shell.bots.as_ref().is_ok_and(|b| b.of(path).id != shell.bot) {
                continue;
            }
            match flow {
                Ok(flow) => {
                    ui.horizontal(|ui| {
                        if ui.button("Run").clicked() {
                            shell.cmds.push(Cmd::Run(flow.clone()));
                        }
                        let n = flow.agents.len();
                        if flow.steps.is_empty() {
                            ui.label(format!("{} ({n} agent{})", flow.name, if n == 1 { "" } else { "s" }));
                        } else {
                            if ui.button("Edit").clicked() {
                                shell.cmds.push(Cmd::Edit(editor::Cmd::Open(Some(path.clone()))));
                            }
                            ui.label(&flow.name);
                        }
                    });
                    let file = std::path::absolute(&path).unwrap_or(path.clone());
                    let runs: Vec<_> = shell.runs.iter().filter(|r| r.flow == file).collect();
                    if let Some(line) = history::summary(&runs) {
                        ui.label(RichText::new(line).size(12.).color(MUTED));
                    }
                    if let Some(maker) = &flow.maker {
                        ui.colored_label(WARN, format!("Made by {}", short(maker, 40)));
                    }
                    if let Ok(bots) = &shell.bots {
                        bots_ui::owner(ui, bots, path, &mut asked);
                    }
                    let mut shares = vec![];
                    share_ui::inputs(ui, path, flow, &mut shares);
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
                        shell.cmds.push(Cmd::SaveSettings(path.clone(), flow.settings()));
                    }
                    let mut sends = vec![];
                    send_ui::section(ui, path, flow, &mut shell.send, &mut sends);
                    shell.cmds.extend(sends.into_iter().map(Cmd::Send));
                    share_ui::give(ui, path, flow, &mut shell.desk, &mut shares);
                    shell.cmds.extend(shares.into_iter().map(Cmd::Share));
                    if approvals != flow.approvals {
                        shell.cmds.push(Cmd::SaveApprovals(path.clone(), flow.approvals.clone()));
                    }
                }
                Err(e) => {
                    ui.colored_label(BAD, format!("{}: {e}", path.display()));
                }
            }
        }
        if let Ok(bots) = &shell.bots
            && bots.all.len() > 1
            && !shell.flows.iter().any(|(path, _)| bots.of(path).id == shell.bot)
        {
            let about = "None yet. Make one here, or choose another bot and hand one of its flows over.";
            ui.label(RichText::new(about).size(12.).color(MUTED));
        }
        shell.cmds.extend(asked.into_iter().map(Cmd::Bots));
        if ui.button("New flow").clicked() {
            shell.cmds.push(Cmd::Edit(editor::Cmd::Open(None)));
        }
        let mut shares = vec![];
        share_ui::take(ui, &mut shell.desk, &mut shares);
        shell.cmds.extend(shares.into_iter().map(Cmd::Share));
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Run on");
            ui.selectable_value(&mut shell.provider, Provider::Codex, "GPT");
            ui.selectable_value(&mut shell.provider, Provider::Claude, "Claude");
        });
        ui.collapsing("Model", |ui| match shell.provider {
            Provider::Codex => {
                ui.label("Uses your ChatGPT plan through the Codex CLI. No API key needed.");
                ui.label("Model");
                let hint = "Codex's own choice";
                ui.add(TextEdit::singleline(&mut shell.gpt_model).hint_text(hint).desired_width(f32::INFINITY));
            }
            Provider::Claude => {
                ui.label("Claude API key, kept until you quit");
                let field = TextEdit::singleline(&mut shell.key).password(true).desired_width(f32::INFINITY);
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
                        ui.colored_label(MUTED, &shell.key_note);
                    }
                }
                #[cfg(not(target_os = "macos"))]
                ui.add(field);
                ui.label("Model");
                ui.add(TextEdit::singleline(&mut shell.model).desired_width(f32::INFINITY));
            }
        });
        let mut let_sleep = shell.settings.let_sleep;
        let mut page_gap = shell.settings.page_gap;
        let mut block_ads = shell.settings.block_ads;
        let (mut agents_always, mut agents_schedule) = (shell.settings.agents_always, shell.settings.agents_schedule);
        #[cfg(target_os = "macos")]
        ui.collapsing("Settings", |ui| {
            let about = "Otherwise 9Flow asks you the first time each one comes, every time 9Flow starts";
            ui.checkbox(&mut agents_always, "Let agents on this computer in without asking").on_hover_text(about);
            let about = "Only flows that worked in a test since their last change";
            ui.checkbox(&mut agents_schedule, "Let them schedule flows without asking").on_hover_text(about);
            let mut on = shell.at_login;
            let about = "9Flow starts with the computer, without a window, so that scheduled flows run";
            if ui.checkbox(&mut on, "Start at login").on_hover_text(about).changed() {
                shell.cmds.push(Cmd::StartAtLogin(on));
            }
            let mut awake = !let_sleep;
            let about = "Only while one runs. Closing the lid still puts a laptop to sleep.";
            ui.checkbox(&mut awake, "Keep the computer awake while a flow runs").on_hover_text(about);
            let_sleep = !awake;
            let about = "Pages load faster. Uses the lists of easylist.to, which 9Flow gets from there every four days. Turn it \
                         off if a site does not work.";
            ui.checkbox(&mut block_ads, "Block ads and trackers").on_hover_text(about);
            let mut gap = shell.settings.page_gap();
            let about = "Counted for each site, over all tabs. More is kinder to the site, and it is less likely to turn you away.";
            ui.horizontal(|ui| {
                let field = egui::DragValue::new(&mut gap).range(0..=60).suffix(" s");
                if ui.add(field).on_hover_text(about).changed() {
                    page_gap = Some(gap);
                }
                ui.label("between pages of one site");
            });
        });
        let chosen = Settings {
            provider: Some(shell.provider),
            claude_model: shell.model.trim().into(),
            gpt_model: shell.gpt_model.trim().into(),
            let_sleep,
            agents_always,
            agents_schedule,
            page_gap,
            block_ads,
        };
        if chosen != shell.settings {
            shell.cmds.push(Cmd::SaveSettingsOfApp(chosen));
        }
        ui.separator();
        ui.label(RichText::new("Agents").strong());
        for (ix, tab) in tabs.iter().enumerate() {
            let Some(agent) = &tab.agent else { continue };
            Frame::new()
                .fill(BG)
                .corner_radius(10)
                .inner_margin(10)
                .stroke(Stroke::new(1.0_f32, AGENTS[ix % AGENTS.len()]))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        if ui.link(RichText::new(&agent.name).strong()).clicked() {
                            shell.cmds.push(Cmd::Select(tab.id));
                        }
                        if matches!(agent.state, State::Working | State::NeedsPerson(_) | State::Approval(_))
                            && ui.small_button("Stop").clicked()
                        {
                            shell.cmds.push(Cmd::Stop(tab.id));
                        }
                    });
                    match &agent.state {
                        State::Working => drop(ui.colored_label(MUTED, "Working")),
                        State::Stopped => drop(ui.colored_label(MUTED, "Stopped")),
                        State::Failed(e) => drop(ui.colored_label(BAD, e)),
                        State::Done(None) => drop(ui.colored_label(GOOD, "Done")),
                        State::Done(Some(path)) => {
                            ui.colored_label(GOOD, "Report saved");
                            if ui.button("Open report").clicked() {
                                shell.cmds.push(Cmd::OpenReport(path.clone()));
                            }
                        }
                        State::NeedsPerson(request) => {
                            ui.colored_label(WARN, request);
                            if ui.button("Continue").clicked() {
                                shell.cmds.push(Cmd::Answer(tab.id, true));
                            }
                        }
                        State::Approval(request) => {
                            ui.colored_label(WARN, request);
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
                        ui.label(RichText::new(short(line, 90)).size(12.).color(MUTED));
                    }
                });
        }
    });
}

fn page(ui: &Ui, tab: &Tab, ix: usize, rect: Rect, small: bool) {
    let page = tab.screen.context();
    if let Some(blit) = if small { tab.small.as_ref().map(|(c, _)| c) } else { Some(&*page) }
        .and_then(|c| c.render_to_parent_callback())
    {
        ui.painter().add(egui::PaintCallback {
            rect,
            callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                let v = info.viewport_in_pixels();
                blit(
                    painter.gl(),
                    euclid::Rect::new(
                        euclid::Point2D::new(v.left_px, v.from_bottom_px),
                        euclid::Size2D::new(v.width_px, v.height_px),
                    ),
                );
            })),
        });
    }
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
