//! The flow editor: kinds of steps on the left, the flow as a tree in the middle, what is chosen on the right.
//!
//! The tree is laid out twice in each frame, first for its size and then for its place, so nothing has to be kept in step
//! with the list of steps.

use egui::{
    Align2, Button, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Margin, Modifiers, Panel, Pos2, Rect,
    RichText, Scene, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, Vec2,
};

use crate::branch;
use crate::editor::{Chosen, Cmd, Editor, Held, name};
use crate::flow::{Kind, Step, WAIT_MAX};
use crate::lang::{said, t, tr};
use crate::look;
use crate::ui::{self, Shell, short};

const CARD: f32 = 264.;
/// Room for the line and the plus between two steps.
const GAP: f32 = 46.;
const HEAD: f32 = 48.;
const LANE_GAP: f32 = 24.;
const LANES: [Color32; 5] = [
    Color32::from_rgb(224, 85, 154),
    Color32::from_rgb(217, 129, 43),
    Color32::from_rgb(178, 63, 224),
    Color32::from_rgb(47, 116, 240),
    Color32::from_rgb(23, 135, 181),
];
/// What the person can add. Places to send to are chosen in the list of flows.
const KINDS: [(Kind, &str); 9] = [
    (Kind::Open, "Go to an address"),
    (Kind::Do, "Search, click, compare"),
    (Kind::Read, "Read and keep the facts"),
    (Kind::Fill, "Type into a page"),
    (Kind::Ask, "Pause until you say yes"),
    (Kind::Wait, "Let some time pass"),
    (Kind::Report, "Have the AI write the result"),
    (Kind::Split, "If this, go here; if not, there"),
    (Kind::Parallel, "Several agents, one tab each"),
];

pub fn draw(ui: &mut Ui, shell: &mut Shell) {
    let Some(editor) = &mut shell.editor else {
        shell.editing_flow = false;
        return;
    };
    let bar = Frame::new().fill(look::panel()).inner_margin(Margin::symmetric(10, 7));
    let (mut back, mut discard, mut cmds) = (false, false, vec![]);
    Panel::top("editor head").frame(bar).show_inside(ui, |ui| head(ui, editor, &mut back, &mut discard, &mut cmds));
    let side = Frame::new().fill(look::panel()).inner_margin(Margin::symmetric(10, 10));
    Panel::left("editor kinds").exact_size(210.).frame(side).show_inside(ui, |ui| kinds(ui, editor));
    Panel::right("editor details").exact_size(350.).frame(side).show_inside(ui, |ui| {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match editor.chosen {
            Chosen::Flow => {
                let file = editor.file.clone();
                whole(ui, editor);
                let flows = shell.flows.iter_mut();
                let saved =
                    flows.filter_map(|(p, f)| Some((p, f.as_mut().ok()?))).find(|(p, _)| Some(&**p) == file.as_ref());
                let Some((path, flow)) = saved else {
                    hint(ui, tr!("Save the flow to give it a schedule."));
                    return;
                };
                let key = std::path::absolute(&path).unwrap_or(path.clone());
                let now = shell.schedules.get(&key);
                #[cfg(target_os = "macos")]
                let changed = ui::schedule(ui, path, flow, now, shell.at_login, &mut shell.cmds);
                #[cfg(not(target_os = "macos"))]
                let changed = ui::schedule(ui, path, flow, now, &mut shell.cmds);
                if changed | ui::report_options(ui, flow) {
                    shell.cmds.push(ui::Cmd::SaveSettings(path.clone(), flow.settings()));
                }
            }
            Chosen::Step(ix) => details(ui, editor, ix),
        });
    });
    canvas(ui, editor);
    shell.cmds.extend(cmds.into_iter().map(ui::Cmd::Edit));
    if discard {
        shell.editor = None;
    }
    if back || discard {
        shell.editing_flow = false;
    }
}

fn head(ui: &mut Ui, e: &mut Editor, back: &mut bool, discard: &mut bool, cmds: &mut Vec<Cmd>) {
    let changed = e.changed();
    ui.horizontal(|ui| {
        if ui.button(tr!("Back")).clicked() {
            if changed {
                e.leaving = true;
            } else {
                *back = true;
            }
        }
        let before = e.flow.clone();
        let field = ui.add(look::entry(&mut e.flow.name).desired_width(280.));
        if field.changed() {
            e.typed(field.id, before);
        }
        let (undo, redo) = e.can_undo();
        let keys = |ui: &Ui, m| !ui.ctx().egui_wants_keyboard_input() && ui.input_mut(|i| i.consume_key(m, Key::Z));
        let redo_key = keys(ui, Modifiers::COMMAND | Modifiers::SHIFT);
        let undo_key = keys(ui, Modifiers::COMMAND);
        if ui.add_enabled(undo, Button::new(tr!("Undo"))).clicked() || undo_key {
            e.undo(false);
        }
        if ui.add_enabled(redo, Button::new(tr!("Redo"))).clicked() || redo_key {
            e.undo(true);
        }
        let problem = e.problem();
        let ready = problem.is_none();
        if ui.add_enabled(ready && changed, Button::new(tr!("Save"))).clicked() {
            cmds.push(Cmd::Save { run: false });
        }
        let run = Button::new(RichText::new(tr!("Save and run")).color(Color32::WHITE)).fill(look::accent());
        if ui.add_enabled(ready, run).on_hover_text(tr!("Runs it in real tabs, where you can watch")).clicked() {
            cmds.push(Cmd::Save { run: true });
        }
        match (&problem, &e.note) {
            (Some(why), _) => drop(ui.colored_label(look::warn(), tr!("Not ready yet: {}", said(why)))),
            (None, Some(Err(why))) => drop(ui.colored_label(look::bad(), why)),
            (None, Some(Ok(done))) if !changed => drop(ui.colored_label(look::good(), done)),
            _ => {}
        }
    });
    if e.leaving && changed {
        ui.horizontal(|ui| {
            ui.colored_label(look::warn(), tr!("This flow has changes that are not saved."));
            if ui.button(tr!("Keep them for later")).clicked() {
                e.leaving = false;
                *back = true;
            }
            *discard = ui.button(tr!("Discard them")).clicked();
            if ui.button(tr!("Stay here")).clicked() {
                e.leaving = false;
            }
        });
    }
}

fn kinds(ui: &mut Ui, e: &mut Editor) {
    ui.label(RichText::new(tr!("Steps")).size(16.).strong());
    hint(ui, tr!("Drag one onto the flow, or click to add it after the chosen step."));
    for (kind, about) in KINDS {
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 42.), Sense::click_and_drag());
        if response.hovered() {
            ui.painter().rect_filled(rect, 9., look::raised());
        }
        tile(ui, rect.left_center() + Vec2::new(22., 0.), kind);
        ui.painter().text(
            rect.left_center() + Vec2::new(46., 0.),
            Align2::LEFT_CENTER,
            t(name(kind)),
            FontId::proportional(14.),
            look::ink(),
        );
        let response = response.on_hover_text(t(about)).on_hover_cursor(CursorIcon::Grab);
        if response.clicked() {
            let at = e.after_chosen();
            e.add(kind, at);
        }
        if response.drag_started() {
            e.held = Some(Held::New(kind));
        }
    }
}

/// How much room the steps from `from` to `to` take, with the gaps around them.
fn size(steps: &[Step], from: usize, to: usize) -> Vec2 {
    let mut all = Vec2::new(CARD, GAP);
    let mut ix = from;
    while ix < to {
        let one = size_of(steps, ix);
        all = Vec2::new(all.x.max(one.x), all.y + one.y + GAP);
        ix = branch::last_of(steps, ix) + 1;
    }
    all
}

fn size_of(steps: &[Step], ix: usize) -> Vec2 {
    let card = Vec2::new(CARD, 58. + 18. * tags(&steps[ix]).len() as f32);
    if !branch::holds(steps[ix].kind) {
        return card;
    }
    let lanes: Vec<_> = branch::paths(steps, ix).into_iter().map(|p| size(steps, p.start + 1, p.end)).collect();
    let wide = lanes.iter().map(|l| l.x + LANE_GAP).sum::<f32>();
    let high = lanes.iter().map(|l| l.y).fold(0., f32::max);
    Vec2::new(wide.max(CARD), card.y + 2. * 20. + HEAD + high)
}

/// The lines under a card's title and text.
fn tags(step: &Step) -> Vec<(String, Color32)> {
    let mut out = vec![];
    if !step.notes.is_empty() {
        out.push((tr!("Note: {}", step.notes.replace('\n', " ")), look::warn()));
    }
    if step.ask_first {
        out.push((tr!("Asks you first").into(), look::link()));
    }
    if step.may_fail {
        out.push((tr!("Goes on if it does not work").into(), look::muted()));
    }
    let learned = step.repeats() && matches!(step.kind, Kind::Do | Kind::Read | Kind::Fill);
    if learned {
        out.push((tr!("Repeats without AI").into(), look::good()));
    }
    out
}

fn text_of(step: &Step) -> (String, Color32) {
    match step.kind {
        Kind::Open => (step.url.clone().unwrap_or(step.prompt.clone()), look::muted()),
        Kind::Wait => (tr!("{} minutes", step.minutes.unwrap_or_default()), look::muted()),
        Kind::Do | Kind::Read | Kind::Fill | Kind::Ask if step.prompt.trim().is_empty() => {
            (tr!("Needs instructions").into(), look::bad())
        }
        _ => (step.prompt.replace('\n', " "), look::muted()),
    }
}

/// Drawing and what the pointer does, for one frame.
struct Canvas<'a> {
    ui: &'a mut Ui,
    steps: &'a [Step],
    editor: &'a Editor,
    pointer: Option<Pos2>,
    /// The gap nearest to what is held: how far away, before which step, and where.
    drop: Option<(f32, usize, Pos2)>,
    /// Where the chosen step is.
    at: Option<Rect>,
    chosen: Option<Chosen>,
    held: Option<Held>,
    add: Option<(Kind, usize)>,
    add_path: Option<usize>,
}

fn canvas(ui: &mut Ui, e: &mut Editor) {
    let area = ui.available_rect_before_wrap();
    ui.painter().rect_filled(area, 0., look::field());
    let whole = size(&e.flow.steps, 0, e.flow.steps.len());
    if e.view != Rect::ZERO && e.room != area.size() {
        // The window changed its size, and the flow keeps its own.
        let zoom = e.room.x / e.view.width();
        let size = area.size() / zoom;
        e.view = Rect::from_min_size(Pos2::new(e.view.center().x - size.x / 2., e.view.top()), size);
    }
    e.room = area.size();
    if e.view == Rect::ZERO {
        // As large as it can be read, from its top.
        // Text is sharpest at its own size, so a flow that nearly fits is not made smaller.
        let zoom = Some(area.width() / (whole.x + 60.)).filter(|z| *z < 0.85).map_or(1., |z| z.max(0.6));
        e.view = Rect::from_center_size(Pos2::ZERO, area.size() / zoom);
        e.view = e.view.translate(Vec2::new(0., e.view.height() / 2. - 24.));
    }
    let mut view = e.view;
    let steps = e.flow.steps.clone();
    let released = ui.input(|i| i.pointer.any_released());
    let inside = ui.ctx().pointer_latest_pos().is_some_and(|p| area.contains(p));
    let scene = Scene::new().zoom_range(0.4..=1.3).max_inner_size(Vec2::splat(f32::INFINITY));
    let done = scene.show(ui, &mut view, |ui| {
        let to_scene = ui.ctx().layer_transform_from_global(ui.layer_id()).unwrap_or_default();
        let pointer = ui.ctx().pointer_latest_pos().filter(|_| inside).map(|p| to_scene * p);
        let mut c = Canvas {
            ui,
            steps: &steps,
            editor: e,
            pointer,
            drop: None,
            at: None,
            chosen: None,
            held: None,
            add: None,
            add_path: None,
        };
        let end = c.start(whole.y);
        c.list(0, steps.len(), Pos2::new(0., end));
        c.finish();
        (c.chosen, c.held, c.add, c.add_path, c.drop, c.at)
    });
    e.view = view;
    let (chosen, held, add, add_path, drop, at) = done.inner;
    if let Some(at) = at.filter(|_| std::mem::take(&mut e.reveal)) {
        let (at, view) = (at.expand(GAP), e.view);
        let by = |low: f32, high: f32, from: f32, to: f32| (low - from).min(0.) + (high - to).max(0.);
        let away = Vec2::new(
            by(at.left(), at.right(), view.left(), view.right()),
            by(at.top(), at.bottom(), view.top(), view.bottom()),
        );
        e.view = view.translate(away);
    }
    if let Some(chosen) = chosen {
        e.chosen = chosen;
    }
    if held.is_some() {
        e.held = held;
    }
    if let Some((kind, at)) = add {
        e.add(kind, at);
    }
    if let Some(part) = add_path {
        e.add_path(part);
    }
    if e.held.is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    }
    if released
        && let Some(held) = e.held.take()
        && let Some((_, at, _)) = drop.filter(|_| inside)
    {
        e.put(held, at);
    }
    let hint = tr!("Scroll to move, hold Command and scroll to zoom");
    ui.painter().text(
        area.left_bottom() + Vec2::new(12., -10.),
        Align2::LEFT_BOTTOM,
        hint,
        FontId::proportional(12.),
        look::muted(),
    );
}

impl Canvas<'_> {
    fn line(&self, from: Pos2, to: Pos2) {
        self.ui.painter().line_segment([from, to], Stroke::new(2.0_f32, look::mark()));
    }

    fn text(&self, at: Pos2, width: f32, text: &str, size: f32, color: Color32) {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(size), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        let galley = self.ui.painter().layout_job(job);
        self.ui.painter().galley(at, galley, color);
    }

    /// The card that says what starts the flow. Returns where the steps begin.
    fn start(&mut self, high: f32) -> f32 {
        let rect = Rect::from_min_size(Pos2::new(-CARD / 2., 0.), Vec2::new(CARD, 50.));
        let response = self.ui.interact(rect, Id::new("start card"), Sense::click());
        let edge = if self.editor.chosen == Chosen::Flow { look::ink() } else { Color32::TRANSPARENT };
        let p = self.ui.painter();
        p.rect(rect, 14., Color32::from_rgb(36, 88, 196), Stroke::new(2.0_f32, edge), StrokeKind::Inside);
        self.text(rect.min + Vec2::new(14., 8.), CARD - 28., tr!("Start"), 15., Color32::WHITE);
        let about = tr!("Schedule, rules and report");
        self.text(rect.min + Vec2::new(14., 28.), CARD - 28., about, 12.5, Color32::from_rgb(226, 232, 255));
        if response.clicked() {
            self.chosen = Some(Chosen::Flow);
        }
        let end = Pos2::new(0., rect.bottom() + high + 14.);
        self.ui.painter().text(
            end,
            Align2::CENTER_CENTER,
            tr!("End of the flow"),
            FontId::proportional(13.),
            look::muted(),
        );
        rect.bottom()
    }

    /// The steps from `from` to `to`, below `top`, with a gap before each and after the last.
    fn list(&mut self, from: usize, to: usize, top: Pos2) -> f32 {
        let mut y = top.y;
        let mut ix = from;
        loop {
            self.gap(ix, Pos2::new(top.x, y));
            y += GAP;
            if ix >= to {
                return y;
            }
            self.node(ix, Pos2::new(top.x, y));
            y += size_of(self.steps, ix).y;
            ix = branch::last_of(self.steps, ix) + 1;
        }
    }

    /// The place before the step at `at`, where another can go.
    fn gap(&mut self, at: usize, top: Pos2) {
        self.line(top, top + Vec2::new(0., GAP));
        // The flow begins with the page it opens.
        if at == 0 {
            return;
        }
        let middle = top + Vec2::new(0., GAP / 2.);
        if let Some(held) = self.editor.held {
            if !self.editor.fits(held, at) {
                return;
            }
            if let Some(pointer) = self.pointer {
                // Up and down counts more, because the gaps of one path lie under each other.
                let away = pointer - middle;
                let far = (away.x * 0.6).hypot(away.y);
                if far < 170. && self.drop.is_none_or(|(best, ..)| far < best) {
                    self.drop = Some((far, at, middle));
                }
            }
            self.ui.painter().circle(middle, 9., look::field(), Stroke::new(2.0_f32, look::accent()));
            return;
        }
        let rect = Rect::from_center_size(middle, Vec2::splat(28.));
        let response = self.ui.interact(rect, Id::new(("gap", at, top.x as i32)), Sense::click());
        let on = response.hovered();
        let (fill, edge) = if on { (look::accent(), look::accent()) } else { (look::field(), look::mark()) };
        let p = self.ui.painter();
        p.circle(middle, 12., fill, Stroke::new(2.0_f32, edge));
        for arm in [Vec2::new(5., 0.), Vec2::new(0., 5.)] {
            p.line_segment(
                [middle - arm, middle + arm],
                Stroke::new(2.0_f32, if on { Color32::WHITE } else { look::ink() }),
            );
        }
        egui::Popup::menu(&response).show(|ui| {
            for (kind, about) in KINDS {
                if ui.button(t(name(kind))).on_hover_text(t(about)).clicked() {
                    self.add = Some((kind, at));
                }
            }
        });
    }

    /// A step, and below it the paths it holds.
    fn node(&mut self, ix: usize, top: Pos2) {
        let step = &self.steps[ix];
        let tags = tags(step);
        let rect = Rect::from_min_size(top - Vec2::new(CARD / 2., 0.), Vec2::new(CARD, 58. + 18. * tags.len() as f32));
        let response = self.ui.interact(rect, Id::new(("card", ix)), Sense::click_and_drag());
        let held =
            matches!(self.editor.held, Some(Held::Step(h)) if (h..=branch::last_of(self.steps, h)).contains(&ix));
        let edge = match () {
            () if self.editor.chosen == Chosen::Step(ix) => look::ink(),
            () if response.hovered() => look::accent(),
            () => look::line(),
        };
        let fill = if held { look::panel() } else { look::card() };
        self.ui.painter().rect(rect, 14., fill, Stroke::new(2.0_f32, edge), StrokeKind::Inside);
        if self.editor.chosen == Chosen::Step(ix) {
            self.at = Some(rect);
        }
        tile(self.ui, rect.min + Vec2::new(28., 29.), step.kind);
        let left = rect.left() + 52.;
        let title = if step.name.is_empty() { t(name(step.kind)) } else { &step.name };
        // The number the log and messages use.
        let title = if ix == 0 { title.to_owned() } else { format!("{}. {title}", self.editor.number(ix)) };
        self.text(Pos2::new(left, rect.top() + 9.), CARD - 64., &title, 14.5, look::ink());
        let (text, color) = text_of(step);
        self.text(Pos2::new(left, rect.top() + 31.), CARD - 64., &text, 12.5, color);
        for (n, (tag, color)) in tags.iter().enumerate() {
            self.text(Pos2::new(left, rect.top() + 50. + 18. * n as f32), CARD - 64., tag, 12.5, *color);
        }
        if response.clicked() {
            self.chosen = Some(Chosen::Step(ix));
        }
        if response.drag_started() && ix > 0 {
            self.held = Some(Held::Step(ix));
        }
        if branch::holds(step.kind) {
            self.lanes(ix, rect.center_bottom());
        }
    }

    fn lanes(&mut self, part: usize, top: Pos2) {
        let paths = branch::paths(self.steps, part);
        let split = self.steps[part].kind == Kind::Split;
        let wides: Vec<_> = paths.iter().map(|p| size(self.steps, p.start + 1, p.end)).collect();
        let whole = wides.iter().map(|w| w.x + LANE_GAP).sum::<f32>();
        let high = wides.iter().map(|w| w.y).fold(0., f32::max);
        let (bar, foot) = (top.y + 20., top.y + 20. + HEAD + high);
        self.line(top, Pos2::new(top.x, bar));
        let mut x = top.x - whole / 2.;
        let mut middles = vec![];
        for (n, (path, wide)) in paths.iter().zip(&wides).enumerate() {
            let middle = x + (wide.x + LANE_GAP) / 2.;
            x += wide.x + LANE_GAP;
            middles.push(middle);
            let last = split && n + 1 == paths.len();
            let color = if last { look::muted() } else { LANES[n % LANES.len()] };
            self.line(Pos2::new(middle, bar), Pos2::new(middle, bar + 6.));
            let rect = Rect::from_min_size(Pos2::new(middle - CARD / 2., bar + 4.), Vec2::new(CARD, HEAD - 4.));
            let response = self.ui.interact(rect, Id::new(("path", path.start)), Sense::click());
            let on = self.editor.chosen == Chosen::Step(path.start);
            let fill = if response.hovered() || on { look::panel() } else { look::field() };
            let edge = if on { look::ink() } else { color };
            self.ui.painter().rect(rect, 12., fill, Stroke::new(2.0_f32, edge), StrokeKind::Inside);
            let step = &self.steps[path.start];
            self.text(rect.min + Vec2::new(12., 5.), CARD - 24., &step.name, 14., look::ink());
            let (when, color) = condition(step, split, last);
            self.text(rect.min + Vec2::new(12., 24.), CARD - 24., &when, 12., color);
            if response.clicked() {
                self.chosen = Some(Chosen::Step(path.start));
            }
            let end = self.list(path.start + 1, path.end, Pos2::new(middle, bar + HEAD));
            self.line(Pos2::new(middle, end), Pos2::new(middle, foot));
        }
        if let (Some(first), Some(last)) = (middles.first(), middles.last()) {
            for y in [bar, foot] {
                self.line(Pos2::new(*first, y), Pos2::new(*last, y));
            }
            // Beside the last path, where the next one would be.
            if split || paths.len() < branch::TOGETHER_MAX {
                let at = Rect::from_center_size(Pos2::new(top.x + whole / 2. + 4., bar + HEAD / 2.), Vec2::splat(24.));
                let about = if split { tr!("Add a path") } else { tr!("Add an agent") };
                if self.ui.put(at, Button::new("+").corner_radius(12)).on_hover_text(about).clicked() {
                    self.add_path = Some(part);
                }
            }
        }
        self.line(Pos2::new(top.x, foot), Pos2::new(top.x, foot + 20.));
    }

    /// What is held, drawn over all the rest.
    fn finish(&mut self) {
        let (Some(held), Some(pointer)) = (self.editor.held, self.pointer) else { return };
        if let Some((_, _, at)) = self.drop {
            let rect = Rect::from_center_size(at, Vec2::new(230., 34.));
            self.ui.painter().rect(rect, 12., look::accent(), Stroke::new(2.0_f32, Color32::WHITE), StrokeKind::Inside);
            let text = tr!("Put it here");
            self.ui.painter().text(at, Align2::CENTER_CENTER, text, FontId::proportional(13.), Color32::WHITE);
        }
        let text = match held {
            Held::New(kind) => t(name(kind)),
            Held::Step(ix) => &self.steps[ix].name,
        };
        let galley = self.ui.painter().layout_no_wrap(short(text, 34), FontId::proportional(14.), Color32::WHITE);
        let at = pointer + Vec2::new(14., -14.);
        let rect = Rect::from_min_size(at, galley.size()).expand2(Vec2::new(10., 7.));
        self.ui.painter().rect_filled(rect, 12., look::sky());
        self.ui.painter().galley(at, galley, Color32::WHITE);
        self.ui.ctx().request_repaint();
    }
}

fn condition(path: &Step, split: bool, last: bool) -> (String, Color32) {
    match (&path.shows, &path.url) {
        _ if last => (tr!("When nothing else fits").into(), look::muted()),
        (Some(words), _) if split => (tr!("Page shows \"{}\"", words), look::muted()),
        _ if split && path.prompt.trim().is_empty() => (tr!("Say when to take it").into(), look::bad()),
        _ if split => (path.prompt.replace('\n', " "), look::muted()),
        (_, Some(url)) => (url.clone(), look::muted()),
        _ => (tr!("Begins on the same page").into(), look::muted()),
    }
}

fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(12.).color(look::muted()));
}

/// A field with its title, which one undo takes back as a whole.
fn field(ui: &mut Ui, e: &mut Editor, title: &str, about: &str, rows: usize, of: impl Fn(&mut Editor) -> &mut String) {
    ui.add_space(8.);
    ui.label(RichText::new(title).strong());
    let before = e.flow.clone();
    // By the step too, or the cursor would jump along when another is chosen.
    let id = Id::new((
        title,
        matches!(e.chosen, Chosen::Flow),
        match e.chosen {
            Chosen::Step(ix) => ix,
            Chosen::Flow => 0,
        },
    ));
    let text = of(e);
    let edit = if rows == 1 { TextEdit::singleline(text) } else { TextEdit::multiline(text).desired_rows(rows) };
    let response = ui.add(edit.id(id).hint_text(about).desired_width(f32::INFINITY).margin(Margin::symmetric(10, 7)));
    if response.changed() {
        e.typed(id, before);
    }
}

fn whole(ui: &mut Ui, e: &mut Editor) {
    ui.label(RichText::new(tr!("The whole flow")).size(16.).strong());
    field(ui, e, tr!("Rules for every step"), tr!("Never buy anything. Keep a link for every number."), 3, |e| {
        &mut e.flow.rules
    });
    hint(ui, tr!("The AI reads these whenever it works on this flow."));
    ui.add_space(8.);
}

fn check(ui: &mut Ui, e: &mut Editor, text: &str, about: &str, of: impl Fn(&mut Editor) -> &mut bool) {
    let mut on = *of(e);
    if look::check(ui, &mut on, text).on_hover_text(about).changed() {
        e.change(|e| *of(e) = on);
    }
}

fn details(ui: &mut Ui, e: &mut Editor, ix: usize) {
    let kind = e.flow.steps[ix].kind;
    if kind == Kind::Path {
        return path(ui, e, ix);
    }
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(32.), Sense::hover());
        tile(ui, rect.center(), kind);
        ui.label(RichText::new(t(name(kind))).size(16.).strong());
    });
    if kind == Kind::Send {
        // Its name leads to the place, which is kept apart from the flow.
        ui.label(&e.flow.steps[ix].name);
        hint(ui, tr!("Choose the place, or remove this step, under Send the report in the list of flows."));
    } else {
        field(ui, e, tr!("Name"), t(name(kind)), 1, |e| &mut e.flow.steps[ix].name);
    }
    let (title, about) = match kind {
        Kind::Do => (tr!("What the agent should do"), tr!("Search for the product name and sort by lowest price.")),
        Kind::Read => (tr!("What to collect"), tr!("Collect the name, price and stock status of the first five.")),
        Kind::Fill => (tr!("What to fill in"), tr!("Fill in the contact form with the details collected before.")),
        Kind::Ask => (tr!("What to ask you"), tr!("Look at the draft in the tab. Press Continue if it is right.")),
        Kind::Report => {
            (tr!("What the report contains"), tr!("A table with name, price and link, then three findings."))
        }
        Kind::Split => (tr!("What to look at"), tr!("Compare today's price with the last report.")),
        _ => ("", ""),
    };
    if !title.is_empty() {
        field(ui, e, title, about, 4, |e| &mut e.flow.steps[ix].prompt);
    }
    match kind {
        Kind::Open => {
            field(ui, e, tr!("Address"), "https://", 1, |e| e.flow.steps[ix].url.get_or_insert_default());
        }
        Kind::Wait => {
            ui.add_space(8.);
            let mut minutes = e.flow.steps[ix].minutes.unwrap_or(10);
            let drag = egui::DragValue::new(&mut minutes).range(1..=WAIT_MAX).suffix(tr!(" minutes"));
            let before = e.flow.clone();
            let response = ui.add(drag);
            if response.changed() {
                e.flow.steps[ix].minutes = Some(minutes);
                e.typed(response.id, before);
            }
            hint(
                ui,
                tr!("9Flow has to stay open meanwhile. To wait for days, make a second flow with its own schedule."),
            );
        }
        Kind::Split | Kind::Parallel => {
            ui.add_space(8.);
            ui.label(RichText::new(if kind == Kind::Split { tr!("Paths") } else { tr!("Agents") }).strong());
            for p in branch::paths(&e.flow.steps, ix) {
                if ui.button(&e.flow.steps[p.start].name).clicked() {
                    e.chosen = Chosen::Step(p.start);
                }
            }
            if ui.button(if kind == Kind::Split { tr!("Add a path") } else { tr!("Add an agent") }).clicked() {
                e.add_path(ix);
            }
        }
        _ => {}
    }
    if matches!(kind, Kind::Do | Kind::Read | Kind::Fill | Kind::Report | Kind::Split) {
        let about = tr!("Use the sale price, not the crossed-out one.");
        field(ui, e, tr!("Notes for this step"), about, 3, |e| &mut e.flow.steps[ix].notes);
        hint(ui, tr!("Exceptions, limits and mistakes to avoid."));
    }
    if ix > 0 && kind != Kind::Ask {
        ui.add_space(8.);
        let about = tr!(
            "The flow stops before it until you press Continue. Buying, sending and deleting have their own setting."
        );
        check(ui, e, tr!("Ask me before this step"), about, |e| &mut e.flow.steps[ix].ask_first);
        let about =
            tr!("The report says what went wrong. It still stops if you say no, or if it is not clear whether a \
                     purchase or a message went through.");
        check(ui, e, tr!("Go on if it does not work"), about, |e| &mut e.flow.steps[ix].may_fail);
    }
    if matches!(kind, Kind::Do | Kind::Read | Kind::Fill) {
        ui.add_space(8.);
        if e.flow.steps[ix].repeats() {
            ui.colored_label(look::good(), tr!("Repeats without AI, the way it was learned."));
            hint(ui, tr!("If you change the instructions or notes, the AI does it once more and learns it again."));
        } else {
            hint(
                ui,
                tr!(
                    "The AI does this step. If it is the same every day, a run you start yourself teaches 9Flow to repeat it."
                ),
            );
        }
    }
    if ix > 0 {
        ui.add_space(12.);
        ui.horizontal(|ui| {
            if kind != Kind::Send && ui.button(tr!("Duplicate")).clicked() {
                e.copy(ix);
            }
            if kind != Kind::Send && ui.button(RichText::new(tr!("Delete")).color(look::bad())).clicked() {
                e.remove(ix);
            }
        });
    }
}

fn path(ui: &mut Ui, e: &mut Editor, ix: usize) {
    let Some(part) = e.part_of(ix) else { return };
    let split = e.flow.steps[part].kind == Kind::Split;
    let paths = branch::paths(&e.flow.steps, part);
    let last = split && paths.last().is_some_and(|p| p.start == ix);
    ui.label(RichText::new(if split { tr!("Path") } else { tr!("Agent") }).size(16.).strong());
    field(ui, e, tr!("Name"), "", 1, |e| &mut e.flow.steps[ix].name);
    if last {
        hint(ui, tr!("This path is taken when nothing else fits. Leave it empty to go straight on."));
    } else if split {
        let mut words = e.flow.steps[ix].shows.is_some();
        ui.add_space(8.);
        ui.label(RichText::new(tr!("Take this path when")).strong());
        let was = words;
        ui.radio_value(&mut words, false, tr!("the AI finds that this is true"));
        ui.radio_value(&mut words, true, tr!("the page shows certain words, without AI"));
        if words != was {
            e.change(|e| e.flow.steps[ix].shows = words.then(String::new));
        }
        if words {
            field(ui, e, tr!("Words on the page"), tr!("Sold out"), 1, |e| {
                e.flow.steps[ix].shows.get_or_insert_default()
            });
        } else {
            field(ui, e, tr!("Condition"), tr!("A price is at least 10% lower than last time."), 3, |e| {
                &mut e.flow.steps[ix].prompt
            });
        }
        hint(ui, tr!("If every path but the last goes by words, the split needs no AI."));
    } else {
        field(ui, e, tr!("Page its tab opens"), "https://", 1, |e| e.flow.steps[ix].url.get_or_insert_default());
        if e.flow.steps[ix].url.as_ref().is_some_and(String::is_empty) {
            e.flow.steps[ix].url = None;
        }
        hint(ui, tr!("Leave it empty to begin on the page the flow is on."));
    }
    ui.add_space(12.);
    let delete = Button::new(RichText::new(tr!("Delete")).color(look::bad()));
    if ui.add_enabled(paths.len() > 2 && !last, delete).clicked() {
        e.remove(ix);
    }
    if paths.len() < 3 {
        hint(ui, tr!("Two are the least. To remove them, delete the step they belong to."));
    }
}

/// The sign of a kind of step.
fn tile(ui: &Ui, at: Pos2, kind: Kind) {
    let color = match kind {
        Kind::Open => Color32::from_rgb(47, 111, 228),
        Kind::Do => Color32::from_rgb(115, 80, 240),
        Kind::Read => Color32::from_rgb(27, 127, 168),
        Kind::Fill => Color32::from_rgb(161, 63, 208),
        Kind::Ask => Color32::from_rgb(138, 90, 0),
        Kind::Wait => Color32::from_rgb(91, 87, 148),
        Kind::Report | Kind::Send => Color32::from_rgb(23, 128, 90),
        Kind::Split | Kind::Path | Kind::End => Color32::from_rgb(192, 58, 122),
        Kind::Parallel => Color32::from_rgb(58, 99, 232),
    };
    let p = ui.painter();
    p.rect_filled(Rect::from_center_size(at, Vec2::splat(32.)), CornerRadius::same(9), color);
    let pen = Stroke::new(2.0_f32, Color32::WHITE);
    // In a square of 24, as the icons were drawn in the design.
    let line = |points: &[(f32, f32)]| {
        let points = points.iter().map(|(x, y)| at + Vec2::new(x - 12., y - 12.) * 0.8).collect();
        p.add(Shape::line(points, pen));
    };
    let round = |x: f32, y: f32, r: f32| {
        p.circle_stroke(at + Vec2::new(x - 12., y - 12.) * 0.8, r * 0.8, pen);
    };
    match kind {
        Kind::Open => {
            round(12., 12., 9.);
            line(&[(3., 12.), (21., 12.)]);
            line(&[(12., 3.), (8.5, 8.), (8.5, 16.), (12., 21.), (15.5, 16.), (15.5, 8.), (12., 3.)]);
        }
        Kind::Do => line(&[(6., 3.), (19., 11.), (13., 12.5), (10., 18.5), (6., 3.)]),
        Kind::Read => {
            line(&[(5., 4.), (19., 4.), (19., 20.), (5., 20.), (5., 4.)]);
            line(&[(8., 9.), (16., 9.)]);
            line(&[(8., 13.), (16., 13.)]);
        }
        Kind::Fill => {
            line(&[(4., 6.), (20., 6.), (20., 18.), (4., 18.), (4., 6.)]);
            line(&[(8., 10.), (8., 14.)]);
        }
        Kind::Ask => drop(p.text(at, Align2::CENTER_CENTER, "?", FontId::proportional(20.), Color32::WHITE)),
        Kind::Wait => {
            round(12., 12., 9.);
            line(&[(12., 7.), (12., 12.), (15., 14.)]);
        }
        Kind::Report => {
            line(&[(6., 3.), (14., 3.), (18., 7.), (18., 21.), (6., 21.), (6., 3.)]);
            line(&[(9., 13.), (11., 15.), (15., 11.)]);
        }
        Kind::Send => line(&[(4., 12.), (20., 5.), (15., 20.), (11., 14.), (4., 12.)]),
        Kind::Split | Kind::Path | Kind::End => {
            line(&[(12., 3.), (12., 9.), (5., 16.), (5., 21.)]);
            line(&[(12., 9.), (19., 16.), (19., 21.)]);
        }
        Kind::Parallel => [5., 12., 19.].iter().for_each(|x| line(&[(*x, 4.), (*x, 20.)])),
    }
}
