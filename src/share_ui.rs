//! The parts of the panel for giving a flow away, taking one in, and filling in its inputs.

use std::path::{Path, PathBuf};

use egui::{RichText, Ui};

use crate::flow::Flow;
use crate::lang::tr;
use crate::look;
use crate::share::{self, Summary};

pub enum Cmd {
    Set {
        flow: PathBuf,
        input: String,
        value: String,
    },
    /// Asks the person for a file.
    #[cfg(target_os = "macos")]
    Choose,
    /// Asks the person where to save.
    #[cfg(target_os = "macos")]
    SaveAs(String),
    Export(PathBuf),
    Import(PathBuf),
    Add,
}

#[derive(Default)]
pub struct Desk {
    /// The flow that is being given away: its file, and a copy that is made ready for others.
    out: Option<(PathBuf, Flow)>,
    replace: String,
    name: String,
    /// The flow that somebody gave, before it is added.
    pub arrived: Option<Flow>,
    pub note: Option<Result<String, String>>,
}

impl Desk {
    pub fn text(&self) -> Result<String, String> {
        share::export(&self.out.as_ref().ok_or(tr!("Choose a flow to share first."))?.1)
    }
}

/// What this flow asks its user.
pub fn inputs(ui: &mut Ui, path: &Path, flow: &mut Flow, cmds: &mut Vec<Cmd>) {
    for input in &flow.inputs {
        let value = flow.values.entry(input.clone()).or_default();
        let empty = value.trim().is_empty();
        ui.colored_label(if empty { look::warn() } else { look::muted() }, input);
        let field = look::entry(value).id_salt((path, "input", input)).desired_width(f32::INFINITY);
        if ui.add(field.hint_text(tr!("Fill this in"))).lost_focus() {
            cmds.push(Cmd::Set { flow: path.to_owned(), input: input.clone(), value: value.clone() });
        }
    }
    // An empty answer is no answer, and the flow must not run with it.
    flow.values.retain(|_, v| !v.trim().is_empty());
}

pub fn give(ui: &mut Ui, path: &Path, flow: &Flow, desk: &mut Desk, cmds: &mut Vec<Cmd>) {
    let shown = egui::CollapsingHeader::new(tr!("Share")).id_salt((path, "share")).show(ui, |ui| {
        if desk.out.as_ref().is_none_or(|(p, _)| p != path) {
            desk.out = Some((path.to_owned(), flow.clone()));
            desk.note = None;
        }
        let Some((_, copy)) = &mut desk.out else { return };
        small(
            ui,
            tr!("Makes a file for somebody else. Your sign-ins, approvals, schedule and places to send to stay here."),
        );
        describe(ui, &share::summary(copy));
        ui.label(RichText::new(tr!("Let the other person fill in")).strong());
        for input in &copy.inputs {
            ui.colored_label(look::good(), input);
        }
        ui.horizontal(|ui| {
            ui.add(look::entry(&mut desk.replace).hint_text(tr!("Hanoi")).desired_width(100.));
            ui.label(tr!("as"));
            ui.add(look::entry(&mut desk.name).hint_text(tr!("City")).desired_width(80.));
        });
        if ui.button(tr!("Replace everywhere")).clicked() {
            desk.note = Some(share::make_input(copy, &desk.replace, desk.name.trim()).map(|n| {
                desk.replace.clear();
                desk.name.clear();
                if n == 1 { tr!("Replaced in 1 place").into() } else { tr!("Replaced in {} places", n) }
            }));
        }
        ui.horizontal(|ui| {
            #[cfg(target_os = "macos")]
            if ui.button(tr!("Save the file")).clicked() {
                cmds.push(Cmd::SaveAs(copy.name.clone()));
            }
            if ui.button(tr!("Start over")).clicked() {
                desk.note = None;
                *copy = flow.clone();
            }
        });
        note(ui, desk.note.as_ref());
    });
    if shown.fully_closed() && desk.out.as_ref().is_some_and(|(p, _)| p == path) {
        desk.out = None;
    }
}

/// Somebody else made it, so the person sees what it does before it is here.
pub fn take(ui: &mut Ui, desk: &mut Desk, cmds: &mut Vec<Cmd>) {
    let Some(flow) = &desk.arrived else {
        #[cfg(target_os = "macos")]
        if ui.button(tr!("Add a flow from a file")).clicked() {
            cmds.push(Cmd::Choose);
        }
        if desk.out.is_none() {
            note(ui, desk.note.as_ref());
        }
        return;
    };
    ui.label(RichText::new(tr!("Add \"{}\"?", flow.name)).strong());
    describe(ui, &share::summary(flow));
    if !flow.inputs.is_empty() {
        ui.label(tr!("You fill in: {}", flow.inputs.join(", ")));
    }
    small(ui, tr!("Only add flows from people you trust. It asks you before steps such as buy or send."));
    let (add, cancel) =
        ui.horizontal(|ui| (ui.button(tr!("Add this flow")).clicked(), ui.button(tr!("Cancel")).clicked())).inner;
    if add {
        cmds.push(Cmd::Add);
    } else if cancel {
        desk.arrived = None;
    }
}

pub fn describe(ui: &mut Ui, s: &Summary) {
    ui.label(tr!("Opens: {}", s.sites.join(", ")));
    if s.inside {
        ui.colored_label(look::warn(), tr!("This is an address on your own computer or network."));
    }
    if s.any_site {
        small(ui, tr!("It may also follow links to any public site."));
    }
    if !s.types.is_empty() {
        ui.label(tr!("Types: {}", s.types.join(" | ")));
    }
    if !s.presses.is_empty() {
        ui.colored_label(look::warn(), tr!("Presses: {}", s.presses.join(", ")));
    }
    if !s.rules.is_empty() {
        ui.colored_label(look::warn(), tr!("Tells the AI before every step: {}", s.rules));
    }
    if s.sends {
        ui.label(tr!("Sends its report to a place that each person chooses."));
    }
    egui::CollapsingHeader::new(tr!("Its {} steps", s.steps.len())).id_salt("steps").show(ui, |ui| {
        for step in &s.steps {
            ui.label(step);
        }
    });
}

pub fn note(ui: &mut Ui, note: Option<&Result<String, String>>) {
    match note {
        Some(Ok(text)) => drop(ui.colored_label(look::good(), text)),
        Some(Err(e)) => drop(ui.colored_label(look::warn(), e)),
        None => {}
    }
}

pub fn small(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(12.).color(look::muted()));
}
