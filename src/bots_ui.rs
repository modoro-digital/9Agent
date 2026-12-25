//! The bots in the panel on the right: choose, make, name and remove them, and give a flow to one.

use std::path::{Path, PathBuf};

use egui::{Color32, RichText, Stroke, TextEdit, Ui};

use crate::bots::{self, Bots};
use crate::ui::{AGENTS, BG, MUTED, RAISED, WARN};

pub enum Cmd {
    Choose(String),
    Add,
    Rename(String, String),
    /// With its sign-ins, for good.
    Remove(String),
    Give(PathBuf, String),
}

/// What is being typed or asked about a bot, by its id.
#[derive(Default)]
pub struct Form {
    naming: Option<(String, String)>,
    focus: bool,
    removing: Option<String>,
}

impl Form {
    pub fn name(&mut self, id: &str, name: &str) {
        self.naming = Some((id.into(), name.into()));
        self.focus = true;
    }
}

pub fn color(bots: &Bots, id: &str) -> Color32 {
    let at = bots.all.iter().position(|b| b.id == id).unwrap_or(0);
    AGENTS[at % AGENTS.len()]
}

pub fn section(ui: &mut Ui, bots: &Bots, chosen: &str, form: &mut Form, cmds: &mut Vec<Cmd>) {
    ui.label(RichText::new("Bots").strong());
    ui.horizontal_wrapped(|ui| {
        for bot in &bots.all {
            let on = bot.id == chosen;
            let edge = Stroke::new(1.5_f32, color(bots, &bot.id));
            let button = egui::Button::new(&bot.name).fill(if on { RAISED } else { BG }).stroke(edge);
            if ui.add(button).clicked() && !on {
                *form = Form::default();
                cmds.push(Cmd::Choose(bot.id.clone()));
            }
        }
        let about = "Another bot has sign-ins of its own, for another account or another job";
        if ui.button("New bot").on_hover_text(about).clicked() {
            cmds.push(Cmd::Add);
        }
    });
    let Some(bot) = bots.get(chosen) else { return };
    if let Some((_, name)) = form.naming.as_mut().filter(|(id, _)| *id == bot.id) {
        let mut done = false;
        ui.horizontal(|ui| {
            let field = ui.add(TextEdit::singleline(name).hint_text("Name").desired_width(160.));
            if std::mem::take(&mut form.focus) {
                field.request_focus();
            }
            done = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) || ui.button("Save").clicked();
        });
        if done {
            cmds.push(Cmd::Rename(bot.id.clone(), name.clone()));
            form.naming = None;
        }
    } else if form.removing.as_ref() == Some(&bot.id) {
        ui.colored_label(WARN, format!("Remove \"{}\"? Its sign-ins are deleted and cannot be brought back.", bot.name));
        ui.horizontal(|ui| {
            if ui.button("Remove it").clicked() {
                cmds.push(Cmd::Remove(bot.id.clone()));
                form.removing = None;
            }
            if ui.button("Keep it").clicked() {
                form.removing = None;
            }
        });
    } else {
        ui.horizontal(|ui| {
            if ui.button("Rename").clicked() {
                form.name(&bot.id, &bot.name);
            }
            if bot.id != bots::MAIN && ui.button("Remove").clicked() {
                form.removing = Some(bot.id.clone());
            }
        });
    }
    if bots.all.len() > 1 {
        let about = "Its tabs and flows use only its own sign-ins.";
        ui.label(RichText::new(about).size(12.).color(MUTED));
    }
}

/// Which bot a flow belongs to. Nothing to choose while there is only one.
pub fn owner(ui: &mut Ui, bots: &Bots, flow: &Path, cmds: &mut Vec<Cmd>) {
    if bots.all.len() < 2 {
        return;
    }
    let now = bots.of(flow);
    let mut to = now.id.clone();
    ui.horizontal(|ui| {
        ui.label("Bot");
        egui::ComboBox::from_id_salt((flow, "bot")).selected_text(&now.name).show_ui(ui, |ui| {
            for bot in &bots.all {
                ui.selectable_value(&mut to, bot.id.clone(), &bot.name);
            }
        });
    });
    if to != now.id {
        cmds.push(Cmd::Give(flow.to_owned(), to));
    }
}
