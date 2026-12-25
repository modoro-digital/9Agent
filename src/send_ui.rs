//! The part of the panel where the person says where a flow sends its report.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use egui::{RichText, Ui};

use crate::composio::{Account, Call, News, Tool};
use crate::flow::{Flow, Kind};
use crate::lang::{said, tr};
use crate::look;
use crate::sends::Place;

pub enum Cmd {
    /// To the end of the flow's file, or for the step that is named already.
    Add {
        flow: PathBuf,
        step: Option<String>,
        place: Place,
    },
    Remove {
        flow: PathBuf,
        step: String,
    },
    Try(Place),
    #[cfg(target_os = "macos")]
    SaveKey(String),
    Accounts,
    Tools {
        app: String,
        search: String,
    },
}

/// The form being filled in. One at a time is enough.
#[derive(Default)]
pub struct Form {
    /// The flow, and the step if it has one already.
    of: Option<(PathBuf, Option<String>)>,
    to: To,
    folder: String,
    url: String,
    key: String,
    accounts: Vec<Account>,
    account: usize,
    search: String,
    tools: Vec<Tool>,
    tool: usize,
    typed: BTreeMap<String, String>,
    pub note: Option<Result<String, String>>,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum To {
    #[default]
    Folder,
    Webhook,
    Composio,
}

impl Form {
    pub fn news(&mut self, news: News) {
        self.note = None;
        match news {
            News::Accounts(Ok(all)) if all.is_empty() => {
                self.note =
                    Some(Err(tr!("No app is connected yet. Connect one on composio.dev, then load again.").into()));
            }
            News::Accounts(Ok(all)) => (self.accounts, self.account, self.tools) = (all, 0, vec![]),
            News::Tools(Ok(all)) if all.is_empty() => {
                self.note = Some(Err(tr!("Nothing found. Try other words.").into()))
            }
            News::Tools(Ok(all)) => {
                (self.tools, self.tool) = (all, 0);
                self.typed = self.tools[0].first_guess();
            }
            News::Accounts(Err(e)) | News::Tools(Err(e)) => self.note = Some(Err(e)),
        }
    }

    pub fn close(&mut self) {
        self.of = None;
        self.note = None;
    }

    fn place(&self) -> Result<Place, String> {
        let place = match self.to {
            To::Folder => {
                let text = self.folder.trim();
                let user = std::env::home_dir().unwrap_or_default();
                let folder = text.strip_prefix("~/").map_or(PathBuf::from(text), |rest| user.join(rest));
                Place::Folder { folder }
            }
            To::Webhook => {
                Place::Webhook { url: self.url.trim().parse().map_err(|_| tr!("Enter the webhook's address."))? }
            }
            To::Composio => {
                let account = self.accounts.get(self.account).ok_or(tr!("Load your apps first."))?;
                let tool = self.tools.get(self.tool).ok_or(tr!("Choose what to do in the app."))?;
                Place::Composio(Call {
                    app: account.app.clone(),
                    account: account.id.clone(),
                    tool: tool.slug.clone(),
                    version: tool.version.clone(),
                    fields: tool.fields(&self.typed)?,
                })
            }
        };
        place.check().map(|()| place)
    }
}

/// Only for flows of steps: the others have no last step to send from.
pub fn section(ui: &mut Ui, path: &Path, flow: &Flow, form: &mut Form, cmds: &mut Vec<Cmd>) {
    if flow.steps.is_empty() {
        return;
    }
    let sends: Vec<_> = flow.steps.iter().filter(|s| s.kind == Kind::Send).collect();
    let title = match sends.len() {
        0 => tr!("Send the report").to_owned(),
        n => tr!("Send the report: {}", n),
    };
    egui::CollapsingHeader::new(title).id_salt((path, "send")).show(ui, |ui| {
        let open = |form: &mut Form, step: Option<String>| {
            form.close();
            form.of = Some((path.to_owned(), step));
        };
        for step in sends {
            match &step.place {
                Some(place) => drop(ui.label(place.words())),
                None => drop(ui.colored_label(look::warn(), tr!("{}: choose where", step.name))),
            }
            ui.horizontal(|ui| {
                if ui.small_button(tr!("Change")).clicked() {
                    open(form, Some(step.name.clone()));
                }
                if ui.small_button(tr!("Remove")).clicked() {
                    cmds.push(Cmd::Remove { flow: path.to_owned(), step: step.name.clone() });
                }
            });
        }
        match &form.of {
            Some((of, _)) if of == path => fill_in(ui, form, cmds),
            _ => {
                if ui.button(tr!("Add a place")).clicked() {
                    open(form, None);
                }
            }
        }
    });
}

fn fill_in(ui: &mut Ui, form: &mut Form, cmds: &mut Vec<Cmd>) {
    ui.horizontal(|ui| {
        ui.selectable_value(&mut form.to, To::Folder, tr!("Folder"));
        ui.selectable_value(&mut form.to, To::Webhook, tr!("Webhook"));
        ui.selectable_value(&mut form.to, To::Composio, tr!("App"));
    });
    match form.to {
        To::Folder => {
            wide(ui, &mut form.folder, "~/Documents/Reports");
        }
        To::Webhook => {
            wide(ui, &mut form.url, "https://");
            small(
                ui,
                tr!("Works with Slack, Discord, n8n, Zapier and Make. Anyone who has this address can send to it."),
            );
        }
        To::Composio => app(ui, form, cmds),
    }
    let place = form.place();
    ui.horizontal(|ui| {
        if ui.add_enabled(place.is_ok(), egui::Button::new(tr!("Send a test"))).clicked()
            && let Ok(place) = &place
        {
            form.note = Some(Ok(tr!("Sending").into()));
            cmds.push(Cmd::Try(place.clone()));
        }
        let save = ui.add_enabled(place.is_ok(), egui::Button::new(tr!("Save")));
        if save.on_hover_text(tr!("From then on, every run sends its report there without asking")).clicked()
            && let (Ok(place), Some((flow, step))) = (&place, &form.of)
        {
            cmds.push(Cmd::Add { flow: flow.clone(), step: step.clone(), place: place.clone() });
        }
        if ui.button(tr!("Cancel")).clicked() {
            form.close();
        }
    });
    match &form.note {
        Some(Ok(note)) => drop(ui.colored_label(look::good(), said(note))),
        Some(Err(e)) => drop(ui.colored_label(look::warn(), e)),
        None => {}
    }
}

fn app(ui: &mut Ui, form: &mut Form, cmds: &mut Vec<Cmd>) {
    small(
        ui,
        tr!(
            "Sends through Composio, a service of another company. It holds your sign-ins to these apps and sees each report. \
         Connect your apps on composio.dev first."
        ),
    );
    if form.accounts.is_empty() {
        #[cfg(target_os = "macos")]
        {
            let field = look::entry(&mut form.key).password(true).hint_text(tr!("Composio API key"));
            ui.add(field.desired_width(f32::INFINITY));
        }
        ui.horizontal(|ui| {
            #[cfg(target_os = "macos")]
            if ui.add_enabled(!form.key.trim().is_empty(), egui::Button::new(tr!("Save key"))).clicked() {
                cmds.push(Cmd::SaveKey(std::mem::take(&mut form.key).trim().to_owned()));
            }
            if ui.button(tr!("Load my apps")).clicked() {
                form.note = Some(Ok(tr!("Loading").into()));
                cmds.push(Cmd::Accounts);
            }
        });
        return;
    }
    let name = |a: &Account| format!("{} ({})", a.app, a.name);
    let before = form.account;
    egui::ComboBox::from_id_salt("app").width(260.).selected_text(name(&form.accounts[form.account])).show_ui(
        ui,
        |ui| {
            for (i, a) in form.accounts.iter().enumerate() {
                ui.selectable_value(&mut form.account, i, name(a));
            }
        },
    );
    if before != form.account {
        form.tools.clear();
    }
    ui.horizontal(|ui| {
        ui.add(look::entry(&mut form.search).hint_text(tr!("send message")).desired_width(130.));
        if ui.button(tr!("Find actions")).clicked() {
            let words = form.search.trim();
            let search = if words.is_empty() { "send message" } else { words }.to_owned();
            form.note = Some(Ok(tr!("Looking").into()));
            cmds.push(Cmd::Tools { app: form.accounts[form.account].app.clone(), search });
        }
    });
    let Some(tool) = form.tools.get(form.tool) else { return };
    let before = form.tool;
    egui::ComboBox::from_id_salt("action").width(260.).selected_text(&tool.slug).show_ui(ui, |ui| {
        for (i, t) in form.tools.iter().enumerate() {
            ui.selectable_value(&mut form.tool, i, &t.slug).on_hover_text(&t.about);
        }
    });
    let tool = &form.tools[form.tool];
    if before != form.tool {
        form.typed = tool.first_guess();
    }
    small(ui, tr!("{report} is the text, {title} the flow's name, {rows} the rows of its table."));
    for input in &tool.inputs {
        let Some(text) = form.typed.get_mut(&input.name) else { continue };
        let star = if input.needed { " *" } else { "" };
        ui.label(format!("{}{star}", input.name)).on_hover_text(&input.about);
        wide(ui, text, &input.kind);
    }
    ui.menu_button(tr!("More fields"), |ui| {
        egui::ScrollArea::vertical().max_height(240.).show(ui, |ui| {
            for input in &tool.inputs {
                if !form.typed.contains_key(&input.name) && ui.button(&input.name).on_hover_text(&input.about).clicked()
                {
                    form.typed.insert(input.name.clone(), String::new());
                    ui.close();
                }
            }
        });
    });
}

fn wide(ui: &mut Ui, text: &mut String, hint: &str) {
    ui.add(look::entry(text).hint_text(hint).desired_width(f32::INFINITY));
}

fn small(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(12.).color(look::muted()));
}
