//! The bots in the panel on the right: choose, make, name and remove them, and give a flow to one.

use std::path::{Path, PathBuf};

use egui::{Color32, RichText, Stroke, TextEdit, Ui};

use crate::bot_file::{self, PASSWORD_MIN};
use crate::bots::{self, Bots};
use crate::share;
use crate::share_ui::{describe, note, small};
use crate::ui::{AGENTS, BG, MUTED, RAISED, WARN};

pub enum Cmd {
    Choose(String),
    Add,
    Rename(String, String),
    /// With its sign-ins, for good.
    Remove(String),
    Give(PathBuf, String),
    /// Asks where to save this bot, by its id, with this password.
    #[cfg(target_os = "macos")]
    SaveAs(String, String),
    Export(String, String, PathBuf),
    /// Asks for a file.
    #[cfg(target_os = "macos")]
    ChooseFile,
    /// The person chose this one. Its password comes next.
    Picked(PathBuf),
    Open(PathBuf, String),
    /// Adds the bot that was opened.
    Take,
}

/// What is being typed or asked about a bot, by its id.
#[derive(Default)]
pub struct Form {
    naming: Option<(String, String)>,
    focus: bool,
    removing: Option<String>,
    /// The password for a file, twice, and whose file.
    saving: Option<(String, [String; 2])>,
    opening: Option<(PathBuf, String)>,
    /// A bot from a file, before it is added.
    arrived: Option<bot_file::Bot>,
    pub note: Option<Result<String, String>>,
}

impl Form {
    pub fn name(&mut self, id: &str, name: &str) {
        self.naming = Some((id.into(), name.into()));
        self.focus = true;
    }

    /// After a wrong password the person can try again.
    pub fn opened(&mut self, bot: Result<bot_file::Bot, String>) {
        match bot {
            Ok(bot) => *self = Self { arrived: Some(bot), ..Self::default() },
            Err(e) => (self.note, self.focus) = (Some(Err(e)), true),
        }
    }

    pub fn take(&mut self) -> Option<bot_file::Bot> {
        self.arrived.take()
    }

    pub fn open(&mut self, path: PathBuf) {
        *self = Self { opening: Some((path, String::new())), focus: true, ..Self::default() };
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
        #[cfg(target_os = "macos")]
        if ui.button("Add a bot from a file").clicked() {
            cmds.push(Cmd::ChooseFile);
        }
    });
    if take(ui, form, cmds) {
        return;
    }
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
        ui.colored_label(
            WARN,
            format!("Remove \"{}\"? Its sign-ins are deleted and cannot be brought back.", bot.name),
        );
        ui.horizontal(|ui| {
            if ui.button("Remove it").clicked() {
                cmds.push(Cmd::Remove(bot.id.clone()));
                form.removing = None;
            }
            if ui.button("Keep it").clicked() {
                form.removing = None;
            }
        });
    } else if form.saving.as_ref().is_some_and(|(id, _)| *id == bot.id) {
        #[cfg(target_os = "macos")]
        save(ui, form, cmds);
    } else {
        ui.horizontal(|ui| {
            if ui.button("Rename").clicked() {
                form.name(&bot.id, &bot.name);
            }
            #[cfg(target_os = "macos")]
            if ui.button("Save to a file").clicked() {
                *form = Form { saving: Some((bot.id.clone(), Default::default())), focus: true, ..Form::default() };
            }
            if bot.id != bots::MAIN && ui.button("Remove").clicked() {
                form.removing = Some(bot.id.clone());
            }
        });
    }
    note(ui, form.note.as_ref());
    if bots.all.len() > 1 {
        let about = "Its tabs and flows use only its own sign-ins.";
        ui.label(RichText::new(about).size(12.).color(MUTED));
    }
}

#[cfg(target_os = "macos")]
fn save(ui: &mut Ui, form: &mut Form, cmds: &mut Vec<Cmd>) {
    let Some((id, [first, second])) = &mut form.saving else { return };
    small(
        ui,
        "For a backup or another computer: the flows of this bot, your answers in them and their schedules. Sign-ins, \
         approvals and places to send to stay here. Without the password nobody can open the file, not even you.",
    );
    let field = ui.add(TextEdit::singleline(first).password(true).hint_text("Password"));
    if std::mem::take(&mut form.focus) {
        field.request_focus();
    }
    ui.add(TextEdit::singleline(second).password(true).hint_text("The same again"));
    let problem = if first.chars().count() < PASSWORD_MIN {
        Some(format!("At least {PASSWORD_MIN} letters"))
    } else {
        (first != second).then(|| "The two are not the same yet".to_owned())
    };
    if let Some(problem) = &problem {
        small(ui, problem);
    }
    let (go, cancel) = ui
        .horizontal(|ui| {
            let go = ui.add_enabled(problem.is_none(), egui::Button::new("Save the file")).clicked();
            (go, ui.button("Cancel").clicked())
        })
        .inner;
    if go {
        cmds.push(Cmd::SaveAs(id.clone(), std::mem::take(first)));
    }
    if go || cancel {
        form.saving = None;
    }
}

/// Adding a bot from a file. Returns whether it takes the place of the rest.
fn take(ui: &mut Ui, form: &mut Form, cmds: &mut Vec<Cmd>) -> bool {
    if let Some(bot) = &form.arrived {
        ui.label(RichText::new(format!("Add the bot \"{}\"?", bot.name)).strong());
        for (n, (flow, schedule)) in bot.flows.iter().enumerate() {
            egui::CollapsingHeader::new(&flow.name).id_salt(("arrived", n)).default_open(true).show(ui, |ui| {
                describe(ui, &share::summary(flow));
                for (input, value) in &flow.values {
                    ui.label(format!("{input}: {value}"));
                }
                if let Some(schedule) = schedule {
                    ui.label(format!("{}, paused until you turn it on", schedule.words()));
                }
            });
        }
        small(
            ui,
            "Only add bots from people you trust. It asks you before steps such as buy or send. Sign in again for it.",
        );
        let (add, cancel) =
            ui.horizontal(|ui| (ui.button("Add this bot").clicked(), ui.button("Cancel").clicked())).inner;
        if add {
            cmds.push(Cmd::Take);
        } else if cancel {
            form.arrived = None;
        }
        return true;
    }
    let Some((path, password)) = &mut form.opening else { return false };
    ui.label(format!("Password for {}", path.file_name().unwrap_or_default().to_string_lossy()));
    let field = ui.add(TextEdit::singleline(password).password(true).hint_text("Password"));
    if std::mem::take(&mut form.focus) {
        field.request_focus();
    }
    let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let (go, cancel) = ui.horizontal(|ui| (ui.button("Open").clicked(), ui.button("Cancel").clicked())).inner;
    if go || entered {
        cmds.push(Cmd::Open(path.clone(), std::mem::take(password)));
    }
    note(ui, form.note.as_ref());
    if cancel {
        *form = Form::default();
    }
    true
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
