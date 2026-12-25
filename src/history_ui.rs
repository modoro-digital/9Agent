//! What ran, when, and how it went: every run at the left, the chosen one with its steps at the right. In the place of the
//! page, since most flows run while nobody looks.
//!
//! Left out: changing or deleting single runs. How long they are kept is under Settings.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::{Align, Color32, ComboBox, FontId, Frame, Label, Layout, Margin, Panel, ScrollArea, Sense, Ui, Vec2, pos2};

use crate::history::Run;
use crate::lang::{said, tr};
use crate::look::{self, Icon};
use crate::tab::Tab;
use crate::ui::{Cmd, Shell, running, short, when};

const ROW: f32 = 52.;
const PICTURE: f32 = 420.;

/// What the person looks at.
#[derive(Default)]
pub struct View {
    /// `None` for all.
    bot: Option<String>,
    flow: Option<PathBuf>,
    problems: bool,
    /// By flow and start, because the list may grow or shrink meanwhile.
    chosen: Option<Key>,
    /// Of the chosen run. `None` for one that cannot be read.
    pictures: HashMap<PathBuf, Option<egui::TextureHandle>>,
}

type Key = (PathBuf, chrono::DateTime<chrono::Local>);

fn key(run: &Run) -> Key {
    (run.flow.clone(), run.started)
}

impl View {
    pub fn of(flow: &Path) -> Self {
        Self { flow: Some(flow.to_owned()), ..Self::default() }
    }

    fn shows(&self, run: &Run, bot: &str) -> bool {
        self.bot.as_deref().is_none_or(|b| b == bot)
            && self.flow.as_ref().is_none_or(|f| *f == run.flow)
            && (!self.problems || problem(run))
    }
}

/// Also a run that went on after a step that did not work. Not one the person ended.
fn problem(run: &Run) -> bool {
    !run.stopped() && (run.error.is_some() || run.steps.iter().any(|s| s.problem.is_some()))
}

fn outcome(run: &Run) -> (&'static str, Color32) {
    match () {
        () if run.stopped() => (tr!("Stopped"), look::muted()),
        () if run.error.is_some() => (tr!("Failed"), look::bad()),
        () if problem(run) => (tr!("Worked in part"), look::warn()),
        () => (tr!("Worked"), look::good()),
    }
}

/// A flow that is gone keeps the name of its file.
fn name(shell: &Shell, file: &Path) -> String {
    let flow = shell.flows.iter().find(|(path, _)| is(path, file)).and_then(|(_, flow)| flow.as_ref().ok());
    flow.map_or_else(|| file.file_stem().unwrap_or_default().to_string_lossy().into_owned(), |f| f.name.clone())
}

fn is(path: &Path, file: &Path) -> bool {
    std::path::absolute(path).is_ok_and(|p| p == file)
}

/// Returns whether it stays open.
pub fn draw(ui: &mut Ui, shell: &mut Shell, tabs: &[Tab], view: &mut View) -> bool {
    let mut open = true;
    let bot_of = |shell: &Shell, run: &Run| shell.bots.as_ref().map(|b| b.of(&run.flow).id.clone()).unwrap_or_default();
    let shown: Vec<usize> =
        (0..shell.runs.len()).rev().filter(|i| view.shows(&shell.runs[*i], &bot_of(shell, &shell.runs[*i]))).collect();
    let head = Frame::new().fill(look::panel()).inner_margin(Margin::symmetric(20, 12));
    Panel::top("history head").frame(head).show_inside(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(look::title(tr!("History"), 18.));
            ui.add_space(12.);
            filters(ui, shell, view);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                open = !look::icon_button(ui, Icon::Close, 28., false, tr!("Close the history")).clicked();
            });
        });
    });
    let chosen = shown.iter().copied().find(|i| view.chosen.as_ref() == Some(&key(&shell.runs[*i])));
    // Something to see at once, and after a filter has hidden the chosen one.
    let chosen = chosen.or(shown.first().copied());
    let list = Frame::new().fill(look::panel()).inner_margin(Margin { left: 12, right: 4, top: 8, bottom: 0 });
    let wide = (ui.available_width() * 0.4).clamp(280., 440.);
    Panel::left("history list").exact_size(wide).frame(list).show_inside(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.;
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW, shown.len(), |ui, rows| {
            for ix in &shown[rows] {
                if row(ui, shell, &shell.runs[*ix], chosen == Some(*ix)) {
                    view.chosen = Some(key(&shell.runs[*ix]));
                    view.pictures.clear();
                }
            }
        });
    });
    let page = Frame::new().fill(look::field()).inner_margin(Margin { left: 24, right: 12, top: 18, bottom: 0 });
    egui::CentralPanel::default().frame(page).show_inside(ui, |ui| match chosen {
        Some(ix) => {
            let run = shell.runs[ix].clone();
            // A new run in front of the list must not take the place of the one that is read.
            view.chosen.get_or_insert_with(|| key(&run));
            let id = (run.flow.clone(), run.started);
            ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| details(ui, shell, tabs, view, &run));
        }
        None if shell.runs.is_empty() => {
            drop(ui.label(tr!(
                "Nothing has run yet. Every run of a flow is written down here, also those on a schedule."
            )));
        }
        None => drop(ui.label(tr!("No run fits what you chose above."))),
    });
    open
}

fn filters(ui: &mut Ui, shell: &Shell, view: &mut View) {
    let before = (view.bot.clone(), view.flow.clone(), view.problems);
    if let Some(bots) = shell.bots.as_ref().ok().filter(|b| b.all.len() > 1) {
        let now = view.bot.as_ref().and_then(|id| bots.get(id)).map_or(tr!("Every bot"), |b| &b.name);
        ComboBox::from_id_salt("history bot").selected_text(short(now, 20)).show_ui(ui, |ui| {
            ui.selectable_value(&mut view.bot, None, tr!("Every bot"));
            for bot in &bots.all {
                ui.selectable_value(&mut view.bot, Some(bot.id.clone()), &bot.name);
            }
        });
    }
    let now = view.flow.as_ref().map_or(tr!("Every flow").into(), |f| name(shell, f));
    ComboBox::from_id_salt("history flow").width(180.).selected_text(short(&now, 26)).show_ui(ui, |ui| {
        ui.selectable_value(&mut view.flow, None, tr!("Every flow"));
        // Of the runs and not of the flows there are: one may have been deleted since.
        let mut files: Vec<_> = shell.runs.iter().map(|r| &r.flow).collect();
        files.sort();
        files.dedup();
        for file in files {
            let of_bot = shell.bots.as_ref().map(|b| &b.of(file).id).ok();
            if view.bot.is_none() || view.bot.as_ref() == of_bot || view.flow.as_ref() == Some(file) {
                ui.selectable_value(&mut view.flow, Some(file.clone()), name(shell, file));
            }
        }
    });
    if before.0 != view.bot {
        view.flow = None;
    }
    look::check(ui, &mut view.problems, tr!("Only problems"));
    if before != (view.bot.clone(), view.flow.clone(), view.problems) {
        view.chosen = None;
        view.pictures.clear();
    }
}

fn row(ui: &mut Ui, shell: &Shell, run: &Run, on: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width() - 8., ROW), Sense::click());
    let (name, (how, color)) = (name(shell, &run.flow), outcome(run));
    let label = format!("{name}, {how} {}", when(run.started));
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, &label));
    if on || response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 9., if on { look::raised() } else { look::raised().gamma_multiply(0.55) });
    }
    ui.painter().circle_filled(pos2(rect.left() + 16., rect.center().y), 4.5, color);
    let (left, width) = (rect.left() + 32., rect.width() - 44.);
    look::line_of_text(ui, pos2(left, rect.center().y - 9.), width, &name, look::bold(13.5), look::ink());
    let about = format!("{how} {}, {}", when(run.started), time(run.seconds));
    look::line_of_text(ui, pos2(left, rect.center().y + 9.), width, &about, FontId::proportional(12.), look::muted());
    response.clicked()
}

fn details(ui: &mut Ui, shell: &mut Shell, tabs: &[Tab], view: &mut View, run: &Run) {
    ui.set_max_width((ui.available_width() - 12.).min(760.));
    let (how, color) = outcome(run);
    ui.add(Label::new(look::title(name(shell, &run.flow), 20.)).wrap());
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(color, how);
        let by = match run.by.as_str() {
            "schedule" => tr!("by its schedule").into(),
            other => tr!("by {}", short(other, 40)),
        };
        let bots = shell.bots.as_ref().ok().filter(|b| b.all.len() > 1);
        let bot = bots.map(|b| tr!(", with {}", b.of(&run.flow).name)).unwrap_or_default();
        let at = run.started.format(tr!("%-d %B %Y, %H:%M"));
        ui.label(look::small(tr!("Started {} {}{}. It took {}.", at, by, bot, time(run.seconds))));
    });
    let cost = match (run.calls, run.tokens_in + run.tokens_out) {
        (0, _) => tr!("It needed no AI.").into(),
        (1, tokens) => tr!("It asked the AI once, for {} tokens.", tokens),
        (calls, tokens) => tr!("It asked the AI {} times, for {} tokens.", calls, tokens),
    };
    ui.label(look::small(cost));
    if let Some(why) = run.error.as_ref().filter(|_| !run.stopped()) {
        ui.add_space(4.);
        ui.add(Label::new(egui::RichText::new(said(why)).color(look::bad())).wrap());
    }
    ui.add_space(6.);
    ui.horizontal_wrapped(|ui| {
        let flow = shell.flows.iter().find(|(path, _)| is(path, &run.flow));
        let works = flow.is_some_and(|(path, _)| running(tabs, path).is_some());
        let ready = flow.and_then(|(_, f)| f.clone().ok()).filter(|_| !works);
        let about = match (works, &ready) {
            (true, _) => tr!("It is running now"),
            (_, None) => tr!("This flow is gone or cannot be read"),
            _ => tr!("Runs the flow as it is today"),
        };
        let again = ui.add_enabled(ready.is_some(), look::primary(tr!("Run again")));
        if again.on_hover_text(about).on_disabled_hover_text(about).clicked() {
            shell.cmds.extend(ready.map(Cmd::Run));
        }
        if let Some(report) = &run.report {
            let there = report.exists();
            let button = ui.add_enabled(there, egui::Button::new(tr!("Open report")));
            if button.on_disabled_hover_text(tr!("The report is not in its place any more")).clicked() {
                shell.cmds.push(Cmd::OpenReport(report.clone()));
            }
        }
    });
    ui.add_space(14.);
    if run.steps.is_empty() {
        ui.label(look::small(tr!("There is no list of steps for this run.")));
        return;
    }
    ui.label(look::title(tr!("Steps"), 14.));
    for step in &run.steps {
        ui.add_space(4.);
        Frame::new().fill(look::card()).corner_radius(12).inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.), Sense::hover());
                let (icon, color) = match step.problem {
                    None => (Icon::Check, look::good()),
                    Some(_) => (Icon::Close, look::bad()),
                };
                icon.paint(ui.painter(), rect.center(), 16., color);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(look::small(format!("{:.1} s", step.seconds)));
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(Label::new(said(&step.name)).truncate());
                    });
                });
            });
            if let Some(why) = &step.problem {
                ui.add(Label::new(egui::RichText::new(said(why)).color(look::bad())).wrap());
            }
            if let Some(file) = &step.picture {
                picture(ui, view, file, &mut shell.cmds);
            }
        });
    }
    ui.add_space(20.);
}

fn picture(ui: &mut Ui, view: &mut View, file: &Path, cmds: &mut Vec<Cmd>) {
    let known = view.pictures.contains_key(file);
    // Only what is on the screen, because a run may have many.
    let size = Vec2::new(PICTURE.min(ui.available_width()), 260.);
    if !known && !ui.is_rect_visible(egui::Rect::from_min_size(ui.cursor().min, size)) {
        ui.allocate_space(size);
        return;
    }
    let ctx = ui.ctx().clone();
    let picture = view.pictures.entry(file.to_owned()).or_insert_with(|| load(&ctx, file));
    let Some(picture) = picture else {
        ui.label(look::small(tr!("Its picture is gone.")));
        return;
    };
    let image = egui::Image::new(&*picture).max_width(PICTURE).corner_radius(8).sense(Sense::click());
    let shown = ui.add(image).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Open the picture"));
    if shown.clicked() {
        cmds.push(Cmd::OpenReport(file.to_owned()));
    }
}

fn load(ctx: &egui::Context, file: &Path) -> Option<egui::TextureHandle> {
    let image = image::open(file).ok()?;
    // Twice as sharp as it is drawn, for screens with fine pixels.
    let image = image.thumbnail(2 * PICTURE as u32, 2000).to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, &image);
    Some(ctx.load_texture("step", image, egui::TextureOptions::LINEAR))
}

fn time(seconds: u64) -> String {
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, s) => tr!("{} s", s),
        (0, m, s) => tr!("{} min {} s", m, s),
        (h, m, _) => tr!("{} h {} min", h, m),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{STOPPED, Step};

    #[test]
    fn only_problems_finds_runs_that_went_on_after_a_failed_step() {
        let run = |error: Option<&str>, problem: Option<&str>| Run {
            flow: "/a.toml".into(),
            agent: String::new(),
            by: "you".into(),
            started: chrono::Local::now(),
            seconds: 0,
            error: error.map(Into::into),
            report: None,
            calls: 0,
            tokens_in: 0,
            tokens_out: 0,
            version: 0,
            steps: vec![Step {
                ix: 0,
                name: "Buy".into(),
                problem: problem.map(Into::into),
                seconds: 0.,
                picture: None,
            }],
        };
        let view = View { problems: true, ..View::default() };
        assert!(view.shows(&run(None, Some("gone")), "main") && view.shows(&run(Some("no page"), None), "main"));
        assert!(!view.shows(&run(None, None), "main") && !view.shows(&run(Some(STOPPED), None), "main"));
        assert!(!View { bot: Some("bot2".into()), ..View::default() }.shows(&run(None, None), "main"));
    }
}
