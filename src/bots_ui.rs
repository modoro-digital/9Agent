//! The bot in the panel beside the page: name it, save it to a file or remove it, and give a flow to it. Choosing one is in
//! `bar.rs`.

use std::path::{Path, PathBuf};

use egui::{Color32, RichText, Ui};

use crate::bot_file::{self, PASSWORD_MIN};
use crate::bots::{self, Bots};
use crate::lang::tr;
use crate::look;
use crate::look::AGENTS;
use crate::share;
use crate::share_ui::{describe, note, small};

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
    if take(ui, form, cmds) {
        return;
    }
    let Some(bot) = bots.get(chosen) else { return };
    if let Some((_, name)) = form.naming.as_mut().filter(|(id, _)| *id == bot.id) {
        let mut done = false;
        ui.horizontal(|ui| {
            let field = ui.add(look::entry(name).hint_text(tr!("Name")).desired_width(160.));
            if std::mem::take(&mut form.focus) {
                field.request_focus();
            }
            done =
                field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) || ui.button(tr!("Save")).clicked();
        });
        if done {
            cmds.push(Cmd::Rename(bot.id.clone(), name.clone()));
            form.naming = None;
        }
    } else if form.removing.as_ref() == Some(&bot.id) {
        ui.colored_label(
            look::warn(),
            tr!("Remove \"{}\"? Its sign-ins are deleted and cannot be brought back.", bot.name),
        );
        ui.horizontal(|ui| {
            if ui.button(tr!("Remove it")).clicked() {
                cmds.push(Cmd::Remove(bot.id.clone()));
                form.removing = None;
            }
            if ui.button(tr!("Keep it")).clicked() {
                form.removing = None;
            }
        });
    } else if form.saving.as_ref().is_some_and(|(id, _)| *id == bot.id) {
        #[cfg(target_os = "macos")]
        save(ui, form, cmds);
    } else {
        ui.horizontal(|ui| {
            if ui.button(tr!("Rename")).clicked() {
                form.name(&bot.id, &bot.name);
            }
            #[cfg(target_os = "macos")]
            if ui.button(tr!("Save to a file")).clicked() {
                *form = Form { saving: Some((bot.id.clone(), Default::default())), focus: true, ..Form::default() };
            }
            if bot.id != bots::MAIN && ui.button(tr!("Remove")).clicked() {
                form.removing = Some(bot.id.clone());
            }
        });
    }
    note(ui, form.note.as_ref());
    if bots.all.len() > 1 {
        let about = tr!("Its tabs and flows use only its own sign-ins.");
        ui.label(RichText::new(about).size(12.).color(look::muted()));
    }
}

#[cfg(target_os = "macos")]
fn save(ui: &mut Ui, form: &mut Form, cmds: &mut Vec<Cmd>) {
    let Some((id, [first, second])) = &mut form.saving else { return };
    small(
        ui,
        tr!(
            "For a backup or another computer: the flows of this bot, your answers in them and their schedules. Sign-ins, \
         approvals and places to send to stay here. Without the password nobody can open the file, not even you."
        ),
    );
    let field = ui.add(look::entry(first).password(true).hint_text(tr!("Password")));
    if std::mem::take(&mut form.focus) {
        field.request_focus();
    }
    ui.add(look::entry(second).password(true).hint_text(tr!("The same again")));
    let problem = if first.chars().count() < PASSWORD_MIN {
        Some(tr!("At least {} letters", PASSWORD_MIN))
    } else {
        (first != second).then(|| tr!("The two are not the same yet").to_owned())
    };
    if let Some(problem) = &problem {
        small(ui, problem);
    }
    let (go, cancel) = ui
        .horizontal(|ui| {
            let go = ui.add_enabled(problem.is_none(), egui::Button::new(tr!("Save the file"))).clicked();
            (go, ui.button(tr!("Cancel")).clicked())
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
        ui.label(RichText::new(tr!("Add the bot \"{}\"?", bot.name)).strong());
        for (n, (flow, schedule)) in bot.flows.iter().enumerate() {
            egui::CollapsingHeader::new(&flow.name).id_salt(("arrived", n)).default_open(true).show(ui, |ui| {
                describe(ui, &share::summary(flow));
                for (input, value) in &flow.values {
                    ui.label(format!("{input}: {value}"));
                }
                if let Some(schedule) = schedule {
                    ui.label(tr!("{}, paused until you turn it on", schedule.words()));
                }
            });
        }
        small(
            ui,
            tr!(
                "Only add bots from people you trust. It asks you before steps such as buy or send. Sign in again for it."
            ),
        );
        let (add, cancel) =
            ui.horizontal(|ui| (ui.button(tr!("Add this bot")).clicked(), ui.button(tr!("Cancel")).clicked())).inner;
        if add {
            cmds.push(Cmd::Take);
        } else if cancel {
            form.arrived = None;
        }
        return true;
    }
    let Some((path, password)) = &mut form.opening else { return false };
    ui.label(tr!("Password for {}", path.file_name().unwrap_or_default().to_string_lossy()));
    let field = ui.add(look::entry(password).password(true).hint_text(tr!("Password")));
    if std::mem::take(&mut form.focus) {
        field.request_focus();
    }
    let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let (go, cancel) = ui.horizontal(|ui| (ui.button(tr!("Open")).clicked(), ui.button(tr!("Cancel")).clicked())).inner;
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
        ui.label(tr!("Bot"));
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
