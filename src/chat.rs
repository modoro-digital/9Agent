//! The chat with 9Flow, as the person likes: a window over the page, a bar at its right side, or in its place. Closed it is a
//! round bubble at the left or right edge.
//!
//! Drawn by 9Flow itself, never inside the page, so a website cannot read it, cover it or press its buttons.

use std::path::PathBuf;

use egui::{
    Align, Align2, Area, Color32, CornerRadius, Frame, Id, Key, KeyboardShortcut, Layout, Margin, Modifiers, Order,
    Panel, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, TextEdit, Ui, UiBuilder, Vec2,
};

use crate::editor;
use crate::flow::{Flow, Kind};
use crate::lang::{said, tr};
use crate::look::{self, Icon, icon_button};
use crate::settings::ChatMode;
use crate::tab::{State, Tab};
use crate::teach::{Line, Status, Taught, Teach};
use crate::ui::{Cmd, Shell, approval, page, short};

const BUBBLE: f32 = 60.;
const EDGE: f32 = 14.;
const WINDOW: Vec2 = Vec2::new(390., 660.);
/// Of the chat beside the page.
const BESIDE_MIN: f32 = 300.;
/// Lines of text stay readable in the full-size chat.
const COLUMN: f32 = 760.;

pub struct Chat {
    pub open: bool,
    left: bool,
    /// How far down the bubble sits, from 0 to 1.
    down: f32,
    /// Where in the bubble the person took hold of it.
    held: Option<Vec2>,
    text: String,
    focus: bool,
    /// What the chat covered in the last frame. Clicks there are not for the page.
    covers: Vec<Rect>,
}

impl Default for Chat {
    fn default() -> Self {
        let (open, left) = (false, false);
        Self { open, left, down: 1., held: None, text: String::new(), focus: false, covers: vec![] }
    }
}

impl Chat {
    /// Whether the pointer, in points, belongs to the chat and not to the page under it.
    pub fn has(&self, at: Pos2) -> bool {
        self.held.is_some() || self.covers.iter().any(|r| r.contains(at))
    }

    /// Opens where the person can say what a new flow should do.
    pub fn teach(&mut self) {
        (self.open, self.focus) = (true, true);
    }
}

fn working<'a>(shell: &Shell, tabs: &'a [Tab]) -> Option<&'a Tab> {
    shell.teach.tab.and_then(|id| tabs.iter().find(|t| t.id == id))
}

/// The chat as a bar at the right, where the panels are too. A panel stands in front of it until it is closed. Must be
/// drawn before what is left for the page is measured.
pub fn beside(ui: &mut Ui, shell: &mut Shell, tabs: &[Tab]) {
    shell.chat.covers.clear();
    if shell.settings.chat != ChatMode::Right || !shell.chat.open {
        return;
    }
    if shell.chat.focus {
        shell.side = None;
    }
    if shell.side.is_some() {
        return;
    }
    let working = working(shell, tabs);
    let most = (ui.available_width() * 0.6).max(BESIDE_MIN);
    let width = shell.settings.chat_width.map_or(WINDOW.x, |w| w as f32);
    let frame = Frame::new().fill(look::panel()).inner_margin(12);
    let bar =
        Panel::right("chat beside").frame(frame).resizable(true).default_size(width).size_range(BESIDE_MIN..=most);
    let rect = bar.show_inside(ui, |ui| body(ui, shell, working)).response.rect;
    // Its edge can be taken hold of from a little to the left, which must not press anything on the page.
    let grip = ui.style().interaction.resize_grab_radius_side;
    let edge = Rect::from_min_max(rect.left_top() - Vec2::new(grip, 0.), rect.left_bottom());
    shell.chat.covers.push(edge);
    let now = rect.width().round() as u32;
    if now != width.round() as u32 && !ui.input(|i| i.pointer.any_down()) {
        let mut settings = shell.settings.clone();
        settings.chat_width = Some(now);
        shell.cmds.push(Cmd::SaveSettingsOfApp(settings));
    }
}

/// The chat over the page.
pub fn draw(ui: &Ui, shell: &mut Shell, tabs: &[Tab], area: Rect) {
    let working = working(shell, tabs);
    match shell.settings.chat {
        ChatMode::Right if shell.chat.open && shell.side.is_none() => return,
        ChatMode::Float if shell.chat.open => window(ui, shell, working, area, false),
        ChatMode::Full if shell.chat.open => return window(ui, shell, working, area, true),
        _ => {}
    }
    bubble(ui, shell, working, area);
}

/// Read once and then kept by egui.
pub fn logo(ctx: &egui::Context) -> egui::TextureHandle {
    let id = Id::new("logo");
    if let Some(logo) = ctx.data(|d| d.get_temp(id)) {
        return logo;
    }
    let bytes = include_bytes!("../assets/logo/chat-bubble/chat-bubble-168.png");
    let image = image::load_from_memory(bytes).expect("part of the program").into_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
    let logo = ctx.load_texture("logo", image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, logo.clone()));
    logo
}

fn bubble_at(chat: &Chat, area: Rect) -> Rect {
    let x = if chat.left { area.left() + EDGE } else { area.right() - EDGE - BUBBLE };
    let y = area.top() + EDGE + chat.down.clamp(0., 1.) * (area.height() - BUBBLE - 2. * EDGE).max(0.);
    Rect::from_min_size(Pos2::new(x, y), Vec2::splat(BUBBLE))
}

fn bubble(ui: &Ui, shell: &mut Shell, working: Option<&Tab>, area: Rect) {
    let ctx = ui.ctx();
    // Open, but a panel stands in front of it.
    let behind = shell.settings.chat == ChatMode::Right && shell.chat.open;
    let chat = &mut shell.chat;
    // Steps aside when it would cover the spot the agent works on.
    if let (Some(tab), None, false) = (working, chat.held, chat.open && !behind) {
        let size = tab.screen.size();
        let scale = Vec2::new(area.width() / size.width.max(1) as f32, area.height() / size.height.max(1) as f32);
        let cursor = area.min + Vec2::new(tab.cursor.x * scale.x, tab.cursor.y * scale.y);
        if bubble_at(chat, area).expand(40.).contains(cursor) {
            chat.left = !chat.left;
        }
    }
    let mut rect = bubble_at(chat, area);
    let id = ui.id().with("bubble");
    if let (Some(grip), Some(at)) = (chat.held, ctx.pointer_latest_pos()) {
        let room = Rect::from_min_max(area.min, area.max - rect.size());
        rect = Rect::from_min_size(room.clamp(at - grip), rect.size());
        ctx.animate_value_with_time(id, rect.left(), 0.);
    } else {
        // Glides to the edge instead of jumping.
        let x = ctx.animate_value_with_time(id, rect.left(), 0.2);
        rect = Rect::from_min_size(Pos2::new(x, rect.top()), rect.size());
    }
    let waits = working.is_some_and(Tab::waits_for_person);
    let area_id = Area::new(id).order(Order::Foreground).fixed_pos(rect.min).constrain(false);
    let response = area_id
        .show(ctx, |ui| {
            let (rect, response) = ui.allocate_exact_size(rect.size(), Sense::click_and_drag());
            let (p, c, r) = (ui.painter(), rect.center(), BUBBLE / 2. - 3.);
            let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.));
            p.image(logo(ui.ctx()).id(), rect, whole, Color32::WHITE);
            if working.is_some() && !waits {
                let turn = ui.input(|i| i.time) as f32 * 5.;
                let arc = (0..=20).map(|i| c + (r - 5.) * Vec2::angled(turn + i as f32 * 0.2)).collect();
                p.add(Shape::line(arc, Stroke::new(3.0_f32, Color32::WHITE)));
                ui.ctx().request_repaint();
            }
            if waits {
                p.circle(rect.right_top() + Vec2::new(-9., 9.), 8., look::warn(), Stroke::new(3.0_f32, Color32::WHITE));
            }
            response.on_hover_text(tr!("Chat with 9Flow. Drag to move."))
        })
        .inner;
    chat.covers.push(rect);
    if response.drag_started() {
        chat.held = ui.input(|i| i.pointer.press_origin()).map(|at| at - rect.min);
    }
    if response.drag_stopped() {
        chat.held = None;
        chat.left = rect.center().x < area.center().x;
        chat.down = (rect.top() - area.top() - EDGE) / (area.height() - BUBBLE - 2. * EDGE).max(1.);
    }
    if response.clicked() {
        chat.open = behind || !chat.open;
        chat.focus = chat.open;
    }
    if chat.open && !behind || chat.held.is_some() {
        return;
    }
    let Some(tab) = working else { return };
    let text = match tab.agent.as_ref().map(|a| &a.state) {
        Some(State::NeedsPerson(what) | State::Approval(what)) => short(&said(what), 70),
        _ => match shell.teach.steps.iter().position(|s| s.status == Status::Now) {
            Some(ix) => tr!("Step {}: {}", ix + 1, short(&shell.teach.steps[ix].step.name, 50)),
            None => tr!("Working on it").into(),
        },
    };
    let (pivot, at) = if chat.left {
        (Align2::LEFT_CENTER, rect.right_center() + Vec2::new(10., 0.))
    } else {
        (Align2::RIGHT_CENTER, rect.left_center() - Vec2::new(10., 0.))
    };
    let says = Area::new(id.with("says")).order(Order::Foreground).pivot(pivot).fixed_pos(at).show(ctx, |ui| {
        let button = egui::Button::new(RichText::new(text).color(Color32::WHITE))
            .fill(look::panel())
            .corner_radius(12)
            .wrap_mode(egui::TextWrapMode::Extend);
        ui.add(button.min_size(Vec2::new(0., 38.)))
    });
    chat.covers.push(says.response.rect);
    if says.inner.clicked() {
        (chat.open, chat.focus) = (true, true);
    }
}

fn window(ui: &Ui, shell: &mut Shell, working: Option<&Tab>, area: Rect, full: bool) {
    let chat = &shell.chat;
    let rect = if full {
        area
    } else {
        let size = WINDOW.min(area.size() - Vec2::splat(2. * EDGE)).max(Vec2::splat(200.));
        let bubble = bubble_at(chat, area);
        let x = if chat.left { bubble.right() + EDGE } else { bubble.left() - EDGE - size.x };
        let lowest = (area.bottom() - EDGE - size.y).max(area.top() + EDGE);
        let y = (bubble.bottom() - size.y).clamp(area.top() + EDGE, lowest);
        Rect::from_min_size(Pos2::new(x, y), size)
    };
    let radius = CornerRadius::same(if full { 0 } else { 18 });
    let layer = Area::new(ui.id().with("chat")).order(Order::Foreground).fixed_pos(rect.min).constrain(false);
    layer.show(ui.ctx(), |ui| {
        let (whole, _) = ui.allocate_exact_size(rect.size(), Sense::click());
        if !full {
            ui.painter().add(look::SHADOW.as_shape(whole, radius));
        }
        ui.painter().rect(whole, radius, look::panel(), Stroke::new(1.0_f32, look::line()), egui::StrokeKind::Inside);
        let column = whole.width().min(COLUMN);
        let inner = Rect::from_center_size(whole.center(), Vec2::new(column, whole.height())).shrink(12.);
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            body(ui, shell, working);
        });
    });
    shell.chat.covers.push(rect);
}

fn body(ui: &mut Ui, shell: &mut Shell, working: Option<&Tab>) {
    Panel::top("chat head").frame(Frame::new()).show_inside(ui, |ui| head(ui, shell));
    let foot = Frame::new().inner_margin(Margin { top: 8, ..Margin::ZERO });
    Panel::bottom("chat foot").frame(foot).show_inside(ui, |ui| composer(ui, shell, working));
    ScrollArea::vertical().auto_shrink(false).stick_to_bottom(true).show(ui, |ui| log(ui, shell, working));
}

/// Returns whether the person chose another one.
pub fn modes(ui: &mut Ui, mode: &mut ChatMode) -> bool {
    let before = *mode;
    let mut all = [
        (ChatMode::Float, tr!("Float"), tr!("A window over the page, which folds into a bubble")),
        (ChatMode::Right, tr!("Right side"), tr!("Page at the left, chat at the right. Drag the line between them.")),
        (
            ChatMode::Full,
            tr!("Full size"),
            tr!("The chat in the place of the page, with a picture of the page while I work"),
        ),
    ];
    // The head of the chat is laid out from the right.
    if ui.layout().prefer_right_to_left() {
        all.reverse();
    }
    ui.spacing_mut().item_spacing.x = 2.;
    for (value, name, about) in all {
        ui.selectable_value(mode, value, name).on_hover_text(about);
    }
    *mode != before
}

fn head(ui: &mut Ui, shell: &mut Shell) {
    ui.horizontal(|ui| {
        // A narrow bar has room for the modes only.
        if ui.available_width() > 320. {
            ui.label(look::title("9Flow", 16.));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, Icon::Close, 26., false, tr!("Fold into a bubble")).clicked() {
                shell.chat.open = false;
            }
            let mut settings = shell.settings.clone();
            if modes(ui, &mut settings.chat) {
                shell.cmds.push(Cmd::SaveSettingsOfApp(settings));
                shell.chat.focus = true;
            }
        });
    });
    let teach = &mut shell.teach;
    if !teach.steps.is_empty() {
        ui.horizontal(|ui| {
            ui.label(tr!("Flow name"));
            ui.add(look::entry(&mut teach.name).desired_width(f32::INFINITY));
        });
    }
    ui.add_space(4.);
}

fn log(ui: &mut Ui, shell: &mut Shell, working: Option<&Tab>) {
    ui.add_space(10.);
    let Shell { teach, flows, cmds, chat, settings, active, .. } = shell;
    if teach.log.is_empty() {
        bubble_of(
            ui,
            tr!(
                "Tell me what to do on this page, in your own words. I will show you each step. If one is wrong, press Fix and say what to change."
            ),
        );
    }
    let (mut fix, mut remove) = (None, None);
    for line in &teach.log {
        match line {
            Line::Agent(text) => bubble_of(ui, &said(text)),
            Line::You(text) => {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    ui.set_max_width(ui.available_width() * 0.9);
                    Frame::new().fill(look::accent()).corner_radius(14).inner_margin(10).show(ui, |ui| {
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.label(RichText::new(text).color(Color32::WHITE))
                        });
                    });
                });
            }
            Line::Step(id) => {
                let Some(ix) = teach.index(*id) else { continue };
                match step(ui, ix, &teach.steps[ix], teach.fixing == Some(*id), working.is_some()) {
                    Some(true) => fix = Some(*id),
                    Some(false) => remove = Some(*id),
                    None => {}
                }
            }
            Line::Report(path) => {
                if ui.button(tr!("Open the report")).clicked() {
                    cmds.push(Cmd::OpenReport(path.clone()));
                }
            }
            Line::Flows => saved_flows(ui, flows, cmds),
        }
    }
    if let Some(id) = fix {
        teach.fixing = Some(id);
        chat.focus = true;
    }
    if let Some(id) = remove {
        teach.remove(id);
    }
    let Some(tab) = working else { return };
    // Only the page of the tab in front is drawn at all.
    if settings.chat == ChatMode::Full && tab.id == *active && picture(ui, tab) {
        cmds.push(Cmd::Select(tab.id));
    }
    match tab.agent.as_ref().map(|a| &a.state) {
        Some(State::NeedsPerson(what)) => {
            ui.colored_label(look::warn(), said(what));
            if ui.button(tr!("Continue")).clicked() {
                cmds.push(Cmd::Answer(tab.id, true));
            }
        }
        Some(State::Approval(what)) => {
            ui.colored_label(look::warn(), said(what));
            approval(ui, tab, cmds);
        }
        _ => drop(ui.colored_label(look::muted(), tr!("Working on the page"))),
    }
}

/// The page the chat stands in front of, so that every action can be seen here too. Returns whether it was clicked.
fn picture(ui: &mut Ui, tab: &Tab) -> bool {
    let size = tab.screen.size();
    let shape = size.height.max(1) as f32 / size.width.max(1) as f32;
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, width * shape), Sense::click());
    ui.scope(|ui| {
        ui.shrink_clip_rect(rect);
        page(ui, tab, 0, rect, false);
    });
    ui.painter().rect_stroke(rect, 0., Stroke::new(1.0_f32, look::line()), egui::StrokeKind::Outside);
    response.on_hover_text(tr!("Show the page")).clicked()
}

fn bubble_of(ui: &mut Ui, text: &str) {
    Frame::new().fill(look::raised()).corner_radius(14).inner_margin(10).show(ui, |ui| ui.label(text));
}

/// Returns `true` for Fix and `false` for Remove.
fn step(ui: &mut Ui, ix: usize, taught: &Taught, fixing: bool, busy: bool) -> Option<bool> {
    let edge = match taught.status {
        _ if fixing => look::warn(),
        Status::Now => look::sky(),
        Status::Done => look::good(),
        Status::Waiting => look::muted(),
    };
    let frame = Frame::new().fill(look::field()).corner_radius(14).inner_margin(10).stroke(Stroke::new(1.5_f32, edge));
    let shown = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(format!("{}. {}", ix + 1, taught.step.name)).strong());
        ui.label(&taught.step.prompt);
        let how = match taught.step.decide {
            _ if taught.step.kind == Kind::Report => tr!("The AI writes this on every run"),
            Some(false) => tr!("Repeated from memory, without AI"),
            _ if taught.step.choose.is_some() => tr!("Chosen by a rule on every run, without AI if the page allows it"),
            _ => tr!("The AI decides on every run"),
        };
        ui.label(RichText::new(how).size(12.).color(look::muted()));
        if !taught.step.notes.is_empty() {
            ui.colored_label(look::warn(), tr!("Remembered: {}", taught.step.notes));
        }
        if busy {
            return None;
        }
        ui.push_id(taught.id, |ui| {
            ui.horizontal(|ui| match (ui.button(tr!("Fix")).clicked(), ui.button(tr!("Remove")).clicked()) {
                (true, _) => Some(true),
                (_, true) => Some(false),
                _ => None,
            })
            .inner
        })
        .inner
    });
    shown.inner
}

fn saved_flows(ui: &mut Ui, flows: &[(PathBuf, Result<Flow, String>)], cmds: &mut Vec<Cmd>) {
    let mut any = false;
    for (path, flow) in flows {
        let Ok(flow) = flow else { continue };
        any = true;
        ui.push_id(path, |ui| {
            ui.horizontal(|ui| {
                if ui.button(tr!("Run")).clicked() {
                    cmds.push(Cmd::Run(flow.clone()));
                }
                if !flow.steps.is_empty() && ui.button(tr!("Edit")).clicked() {
                    cmds.push(Cmd::Edit(editor::Cmd::Open(Some(path.clone()))));
                }
                ui.label(&flow.name);
            })
        });
    }
    if !any {
        ui.colored_label(look::muted(), tr!("You have no saved flows yet."));
    }
}

fn composer(ui: &mut Ui, shell: &mut Shell, working: Option<&Tab>) {
    ui.horizontal_wrapped(|ui| suggestions(ui, shell, working));
    let Shell { teach, chat, cmds, .. } = shell;
    let fixing = teach.fixing.and_then(|id| teach.index(id));
    if let Some(ix) = fixing {
        ui.horizontal(|ui| {
            ui.colored_label(look::warn(), tr!("Correcting step {}", ix + 1));
            if ui.small_button(tr!("Cancel")).clicked() {
                teach.fixing = None;
            }
        });
    }
    let hint = match fixing {
        Some(_) => tr!("What should be different?"),
        None if teach.steps.is_empty() => tr!("What should I do on this page?"),
        None => tr!("Add more steps, or say what is wrong"),
    };
    let field = ui.add(
        TextEdit::multiline(&mut chat.text)
            .hint_text(hint)
            .desired_rows(3)
            .desired_width(f32::INFINITY)
            .margin(Margin::symmetric(12, 9))
            .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter)),
    );
    if std::mem::take(&mut chat.focus) {
        field.request_focus();
    }
    let enter = field.has_focus() && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift);
    let ready = working.is_none() && !chat.text.trim().is_empty();
    let send =
        ui.add_enabled(ready, egui::Button::new(RichText::new(tr!("Send")).color(Color32::WHITE)).fill(look::accent()));
    if ready && (enter || send.clicked()) {
        cmds.push(Cmd::Say(std::mem::take(&mut chat.text).trim().to_owned()));
    }
}

/// What the person can tap instead of typing. Follows the situation.
fn suggestions(ui: &mut Ui, shell: &mut Shell, working: Option<&Tab>) {
    let Shell { teach, chat, cmds, .. } = shell;
    let mut offer = |text: &str| {
        let button =
            egui::Button::new(text).fill(look::panel()).stroke(Stroke::new(1.0_f32, look::link())).corner_radius(16);
        ui.add(button).clicked()
    };
    if let Some(tab) = working {
        if offer(tr!("Stop")) {
            cmds.push(Cmd::Stop(tab.id));
        }
        return;
    }
    if teach.fixing.is_some() {
        return;
    }
    if teach.steps.is_empty() {
        if offer(tr!("Help me create a Flow")) {
            teach.log.push(Line::You(tr!("Help me create a Flow").into()));
            teach.agent_says(tr!(
                "Open the website it should start on, then tell me here what to do, one step after another."
            ));
            chat.focus = true;
        }
        if offer(tr!("Build it by hand")) {
            cmds.push(Cmd::Edit(editor::Cmd::Open(None)));
        }
    } else {
        if offer(tr!("Save as Flow")) {
            cmds.push(Cmd::SaveLesson);
        }
        if offer(tr!("Run it again")) {
            cmds.push(Cmd::RepeatLesson);
        }
        if offer(tr!("Start over")) {
            *teach = Teach::default();
            return;
        }
    }
    for (text, answer) in
        [(tr!("Run a Flow"), tr!("Which one?")), (tr!("List my Flows"), tr!("These are your saved Flows."))]
    {
        if offer(text) {
            teach.log.push(Line::You(text.into()));
            teach.agent_says(answer);
            teach.log.push(Line::Flows);
        }
    }
}
