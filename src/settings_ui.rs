//! The settings, in the place of the page: the AI accounts that run flows, what is the same for all flows, and what agents
//! outside may do.
//!
//! Left out on purpose: changing accounts by itself when a limit is reached. Which company gets the person's pages is
//! their choice.

use std::collections::{BTreeMap, BTreeSet};

use egui::{
    Align, Color32, ComboBox, FontId, Frame, Label, Layout, Margin, Panel, RichText, ScrollArea, Sense, Ui, Vec2, pos2,
    vec2,
};

use crate::chat;
use crate::codex_account::{Account, Limit, State};
use crate::lang::{self, said, tr};
use crate::look::{self, Icon};
use crate::providers::{Model, Provider};
use crate::settings::Settings;
use crate::ui::{Cmd as Ask, Shell, when};

const WIDTH: f32 = 720.;
const CODEX_PAGE: &str = "https://developers.openai.com/codex/cli";
const OLLAMA_PAGE: &str = "https://ollama.com/download";
/// With fewer than this, a search is only in the way.
const MANY: usize = 12;

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Section {
    #[default]
    Models,
    General,
    Agents,
}

pub enum Cmd {
    /// Who is signed in to ChatGPT, and which keys are saved.
    Look,
    SignIn,
    StopSignIn,
    Load(Provider),
    #[cfg(target_os = "macos")]
    SaveKey(Provider),
    #[cfg(target_os = "macos")]
    ForgetKey(Provider),
    /// In the person's usual browser, where they are signed in already.
    Open(&'static str),
}

/// What came of a question to one of the companies.
pub enum News {
    Gpt(Result<(State, Vec<Model>), String>),
    SignedIn(Result<(), String>),
    Models(Provider, Result<Vec<Model>, String>),
}

/// What is known of the accounts. Kept while 9Flow runs, so opening the settings again needs no new questions.
#[derive(Default)]
pub struct Accounts {
    open: Option<Provider>,
    search: String,
    /// Which model to look for in the open list.
    find: String,
    /// Keys as typed. They work until 9Flow quits, also without being saved.
    pub keys: BTreeMap<Provider, String>,
    /// Those with a key in the Keychain.
    pub saved: BTreeSet<Provider>,
    pub notes: BTreeMap<Provider, String>,
    /// `None` while the list is on its way.
    models: BTreeMap<Provider, Option<Result<Vec<Model>, String>>>,
    /// `None` until Codex has answered.
    gpt: Option<Result<State, String>>,
    looking: bool,
    pub signing_in: Option<tokio::task::AbortHandle>,
}

impl Accounts {
    pub fn news(&mut self, news: News) {
        match news {
            News::Gpt(Ok((state, models))) => {
                self.looking = false;
                self.gpt = Some(Ok(state));
                self.models.insert(Provider::Codex, Some(Ok(models)));
            }
            News::Gpt(Err(e)) => {
                self.looking = false;
                self.gpt = Some(Err(e));
            }
            News::SignedIn(result) => {
                self.signing_in = None;
                self.notes.remove(&Provider::Codex);
                if let Err(e) = result {
                    self.notes.insert(Provider::Codex, tr!("Not signed in: {}", said(&e)));
                }
            }
            News::Models(provider, found) => drop(self.models.insert(provider, Some(found))),
        }
    }

    /// Asked again at the next look, for example because the key changed.
    pub fn forget_models(&mut self, provider: Provider) {
        self.models.remove(&provider);
    }

    fn has_key(&self, provider: Provider) -> bool {
        self.keys.get(&provider).is_some_and(|k| !k.trim().is_empty())
            || self.saved.contains(&provider)
            || provider.key_in_environment().is_some()
    }

    /// How it stands with an account, in a few words.
    fn state(&self, provider: Provider) -> (String, Color32) {
        let quiet = |text: &str| (text.to_owned(), look::muted());
        match provider {
            Provider::Codex => match &self.gpt {
                _ if self.signing_in.is_some() => quiet(tr!("Signing in")),
                None => quiet(tr!("Looking")),
                Some(Err(_)) => (tr!("Does not answer").into(), look::bad()),
                Some(Ok(State::NotInstalled)) => quiet(tr!("Codex is not installed")),
                Some(Ok(State::SignedOut)) => quiet(tr!("Not signed in")),
                Some(Ok(State::SignedIn(a))) if a.reached => (tr!("Limit reached").into(), look::warn()),
                Some(Ok(State::SignedIn(_))) => (tr!("Signed in").into(), look::good()),
            },
            Provider::Ollama => match self.models.get(&provider) {
                Some(Some(Ok(_))) => (tr!("Running").into(), look::good()),
                Some(Some(Err(_))) => quiet(tr!("Not ready")),
                _ => quiet(tr!("On this computer")),
            },
            _ => match self.models.get(&provider) {
                _ if !self.has_key(provider) => quiet(tr!("No API key")),
                Some(Some(Err(_))) => (tr!("Does not work").into(), look::bad()),
                Some(Some(Ok(_))) => (tr!("Works").into(), look::good()),
                _ => quiet(tr!("Has a key")),
            },
        }
    }

    /// The name the company gives a model, once its list is here.
    fn model_name(&self, provider: Provider, id: &str) -> String {
        if id.is_empty() {
            return if provider == Provider::Codex {
                tr!("Chosen by Codex").into()
            } else {
                tr!("No model chosen").into()
            };
        }
        let list = self.models.get(&provider).and_then(|m| m.as_ref()?.as_ref().ok());
        list.and_then(|l| l.iter().find(|m| m.id == id)).map_or(id, |m| &m.name).to_owned()
    }
}

/// Returns whether it stays open.
pub fn draw(ui: &mut Ui, shell: &mut Shell, section: &mut Section) -> bool {
    let mut open = true;
    let nav = Frame::new().fill(look::panel()).inner_margin(Margin { left: 14, right: 14, top: 16, bottom: 0 });
    Panel::left("settings list").exact_size(210.).frame(nav).show_inside(ui, |ui| {
        ui.label(look::title(tr!("Settings"), 18.));
        ui.add_space(8.);
        for (one, name) in [
            (Section::Models, tr!("AI models")),
            (Section::General, tr!("General")),
            (Section::Agents, tr!("Other agents")),
        ] {
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::click());
            let on = *section == one;
            response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, name));
            if on || response.hovered() || response.has_focus() {
                ui.painter().rect_filled(rect, 9., look::raised());
            }
            let font = if on { look::bold(13.5) } else { FontId::proportional(13.5) };
            let at = pos2(rect.left() + 12., rect.center().y);
            look::line_of_text(ui, at, rect.width() - 20., name, font, look::ink());
            if response.clicked() {
                *section = one;
            }
        }
    });
    let page = Frame::new().fill(look::field()).inner_margin(Margin { left: 32, right: 12, top: 18, bottom: 0 });
    egui::CentralPanel::default().frame(page).show_inside(ui, |ui| {
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            open = !look::icon_button(ui, Icon::Close, 28., false, tr!("Close the settings")).clicked();
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ScrollArea::vertical().id_salt(*section as u8).auto_shrink(false).show(ui, |ui| {
                    ui.set_max_width((ui.available_width() - 16.).min(WIDTH));
                    let mut chosen = shell.settings.clone();
                    match section {
                        Section::Models => models(ui, shell, &mut chosen),
                        Section::General => general(ui, shell, &mut chosen),
                        Section::Agents => agents(ui, &mut chosen),
                    }
                    if chosen != shell.settings {
                        shell.cmds.push(Ask::SaveSettingsOfApp(chosen));
                    }
                    ui.add_space(24.);
                });
            });
        });
    });
    open
}

fn models(ui: &mut Ui, shell: &mut Shell, chosen: &mut Settings) {
    let accounts = &mut shell.accounts;
    let mut asks = vec![];
    if accounts.gpt.is_none() && !accounts.looking {
        accounts.looking = true;
        asks.push(Cmd::Look);
    }
    ui.label(look::title(tr!("AI models"), 18.));
    ui.add(
        Label::new(tr!("Whose model works for you when a flow needs one. Steps 9Flow has learned run without any."))
            .wrap(),
    );
    ui.add_space(8.);
    ui.horizontal(|ui| {
        let width = ui.available_width() - 40.;
        let search = look::entry(&mut accounts.search).background_color(look::card());
        ui.add(search.hint_text(tr!("Search providers")).desired_width(width));
        if look::icon_button(ui, Icon::Reload, 30., false, tr!("Look at every account again")).clicked() {
            accounts.models.clear();
            accounts.gpt = None;
        }
    });
    ui.add_space(6.);
    let words = accounts.search.trim().to_lowercase();
    let fits = |p: &Provider| format!("{} {}", p.name(), p.about()).to_lowercase().contains(&words);
    let shown: Vec<_> = Provider::ALL.into_iter().filter(fits).collect();
    if shown.is_empty() {
        ui.label(look::small(tr!("No provider with this name can run flows here.")));
    }
    Frame::new().fill(look::card()).corner_radius(14).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.;
        for (ix, provider) in shown.into_iter().enumerate() {
            if ix > 0 {
                let line = ui.available_rect_before_wrap();
                ui.painter().hline(line.x_range().shrink(16.), line.top(), (1.0_f32, look::line()));
            }
            row(ui, accounts, provider, chosen, &mut asks);
            if accounts.open == Some(provider) {
                let inside = Margin { left: 60, right: 18, top: 0, bottom: 18 };
                Frame::new().inner_margin(inside).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 7.;
                    ui.set_width(ui.available_width());
                    account(ui, accounts, provider, chosen, &mut asks);
                });
            }
        }
    });
    ui.add_space(12.);
    backup(ui, accounts, chosen);
    shell.cmds.extend(asks.into_iter().map(Ask::Accounts));
}

fn backup(ui: &mut Ui, accounts: &Accounts, chosen: &mut Settings) {
    ui.horizontal(|ui| {
        ui.label(tr!("When its limit is reached, go on with"));
        let name = chosen.backup.map_or(tr!("nobody"), Provider::name);
        ComboBox::from_id_salt("backup").selected_text(name).show_ui(ui, |ui| {
            ui.selectable_value(&mut chosen.backup, None, tr!("nobody"));
            for provider in Provider::ALL {
                let model = provider == Provider::Codex || !chosen.model(provider).is_empty();
                let lets_in = provider.key().is_none() || accounts.has_key(provider);
                if model && lets_in && chosen.provider != Some(provider) {
                    ui.selectable_value(&mut chosen.backup, Some(provider), provider.name());
                }
            }
        });
    });
    let about = tr!(
        "The other provider then sees the pages of that step. It takes over only before anything was done, so that \
                 nothing happens twice. With nobody, the flow stops and tells you."
    );
    ui.add(Label::new(look::small(about)).wrap());
}

fn row(ui: &mut Ui, accounts: &mut Accounts, provider: Provider, chosen: &mut Settings, asks: &mut Vec<Cmd>) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 60.), Sense::click());
    let open = accounts.open == Some(provider);
    let (state, color) = accounts.state(provider);
    let label = format!("{}, {state}", provider.name());
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::CollapsingHeader, true, open, &label));
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect.shrink(4.), 10., look::raised().gamma_multiply(0.6));
    }
    let middle = rect.center().y;
    // Letters and not logos, which belong to the companies.
    let round = pos2(rect.left() + 34., middle);
    let hue = look::AGENTS[provider as usize % look::AGENTS.len()];
    ui.painter().circle_filled(round, 15., hue);
    let letter = &provider.name()[..1];
    ui.painter().text(round, egui::Align2::CENTER_CENTER, letter, look::bold(14.), Color32::WHITE);
    let left = rect.left() + 60.;
    look::line_of_text(ui, pos2(left, middle - 9.), 180., provider.name(), look::bold(14.), look::ink());
    look::line_of_text(ui, pos2(left, middle + 10.), 180., &state, FontId::proportional(12.), color);
    let model = accounts.model_name(provider, &chosen.model(provider));
    let room = rect.right() - left - 190. - 130.;
    look::line_of_text(ui, pos2(left + 190., middle), room, &model, FontId::proportional(13.), look::muted());
    let icon = if open { Icon::Down } else { Icon::Right };
    icon.paint(ui.painter(), pos2(rect.right() - 24., middle), 16., look::muted());
    let button = egui::Rect::from_center_size(pos2(rect.right() - 80., middle), vec2(72., 28.));
    let mut place = look::at(ui, button);
    if chosen.provider == Some(provider) {
        ui.painter().rect_filled(button, 14., look::accent().gamma_multiply(0.18));
        ui.painter().text(button.center(), egui::Align2::CENTER_CENTER, tr!("In use"), look::bold(12.), look::link());
    } else {
        let ready = provider == Provider::Codex || !chosen.model(provider).is_empty();
        let use_it = place.add_enabled_ui(ready, |ui| ui.add_sized(button.size(), egui::Button::new(tr!("Use")))).inner;
        let about = tr!("Let {} work from now on, also for flows on a schedule", provider.name());
        if use_it.on_hover_text(about).on_disabled_hover_text(tr!("Choose a model first")).clicked() {
            chosen.provider = Some(provider);
        }
    }
    if response.clicked() {
        accounts.open = (!open).then_some(provider);
        accounts.find.clear();
        let known = accounts.models.contains_key(&provider);
        if !open && !known && provider != Provider::Codex && (provider.key().is_none() || accounts.has_key(provider)) {
            asks.push(Cmd::Load(provider));
        }
    }
    for ask in asks.iter() {
        if let Cmd::Load(p) = ask {
            accounts.models.insert(*p, None);
        }
    }
}

/// The inside of an open row: the sign-in or key, then the models.
fn account(ui: &mut Ui, accounts: &mut Accounts, provider: Provider, chosen: &mut Settings, asks: &mut Vec<Cmd>) {
    ui.add(Label::new(look::small(provider.about())).wrap());
    let ready = match provider {
        Provider::Codex => gpt(ui, accounts, asks),
        Provider::Ollama => {
            let about =
                tr!("Pages are long. In the settings of Ollama, give models a context of 32k or more, or they forget \
                         the start of a page.");
            ui.add(Label::new(look::small(about)).wrap());
            true
        }
        _ => key(ui, accounts, provider, asks),
    };
    if let Some(note) = accounts.notes.get(&provider) {
        ui.add(Label::new(look::small(said(note))).wrap());
    }
    if ready {
        ui.add_space(6.);
        ui.label(look::title(tr!("Model"), 13.5));
        choose(ui, accounts, provider, chosen, asks);
    }
}

fn gpt(ui: &mut Ui, accounts: &mut Accounts, asks: &mut Vec<Cmd>) -> bool {
    if accounts.signing_in.is_some() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(tr!("Finish signing in on the page of OpenAI in your browser."));
        });
        if ui.button(tr!("Cancel")).clicked() {
            asks.push(Cmd::StopSignIn);
        }
        return false;
    }
    match &accounts.gpt {
        None => drop(ui.spinner()),
        Some(Err(e)) => drop(ui.add(Label::new(RichText::new(said(e)).color(look::bad())).wrap())),
        Some(Ok(State::NotInstalled)) => {
            ui.add(
                Label::new(tr!("GPT works here through Codex, a free program of OpenAI. Install it, then look again."))
                    .wrap(),
            );
            ui.horizontal(|ui| {
                if ui.add(look::primary(tr!("How to install Codex"))).clicked() {
                    asks.push(Cmd::Open(CODEX_PAGE));
                }
                if ui.button(tr!("Look again")).clicked() {
                    asks.push(Cmd::Look);
                }
            });
        }
        Some(Ok(State::SignedOut)) => {
            if ui.add(look::primary(tr!("Continue with ChatGPT")).min_size(vec2(0., 34.))).clicked() {
                asks.push(Cmd::SignIn);
            }
            let about =
                tr!("Opens OpenAI's own page in your browser. 9Flow never sees your password. The sign-in is that of \
                         Codex, so other programs with Codex on this computer use it too.");
            ui.add(Label::new(look::small(about)).wrap());
        }
        Some(Ok(State::SignedIn(account))) => {
            signed_in(ui, account);
            let about = tr!("Signs Codex in with another account, for every program on this computer that uses Codex");
            if ui.button(tr!("Use another account")).on_hover_text(about).clicked() {
                asks.push(Cmd::SignIn);
            }
            return true;
        }
    }
    false
}

fn signed_in(ui: &mut Ui, account: &Account) {
    ui.horizontal_wrapped(|ui| {
        ui.label(look::title(&account.who, 13.5));
        if !account.plan.is_empty() {
            ui.label(look::small(tr!("{} plan", capital(&account.plan))));
        }
    });
    for limit in &account.limits {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(74., 18.), Sense::hover());
            let at = pos2(rect.left(), rect.center().y);
            look::line_of_text(ui, at, 74., &window(limit), FontId::proportional(12.5), look::muted());
            let (rect, _) = ui.allocate_exact_size(vec2(160., 18.), Sense::hover());
            let bar = egui::Rect::from_center_size(rect.center(), vec2(160., 6.));
            ui.painter().rect_filled(bar, 3., look::raised());
            let color = match limit.used {
                100.. => look::bad(),
                80.. => look::warn(),
                _ => look::accent(),
            };
            let full = bar.width() * limit.used.min(100) as f32 / 100.;
            if limit.used > 0 {
                let part = egui::Rect::from_min_size(bar.min, vec2(full.max(6.), bar.height()));
                ui.painter().rect_filled(part, 3., color);
            }
            let again = limit.resets.filter(|_| limit.used > 0).map(|t| tr!(", starts again {}", when(t)));
            ui.label(look::small(tr!("{}% used{}", limit.used, again.unwrap_or_default())));
        });
    }
    if account.reached {
        let about =
            tr!("OpenAI takes no more work on this plan for now. Flows that need a model fail until then, unless you \
                     use another provider below.");
        ui.add(Label::new(RichText::new(about).color(look::warn())).wrap());
    }
}

fn window(limit: &Limit) -> String {
    match limit.minutes {
        10080 => tr!("Week").into(),
        m if m % 1440 == 0 => tr!("{} days", m / 1440),
        m if m % 60 == 0 => tr!("{} hours", m / 60),
        m => tr!("{} minutes", m),
    }
}

fn capital(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// Returns whether there is one.
fn key(ui: &mut Ui, accounts: &mut Accounts, provider: Provider, asks: &mut Vec<Cmd>) -> bool {
    let Some((page, variable)) = provider.key() else { return true };
    let saved = accounts.saved.contains(&provider);
    let hint = match (saved, provider.key_in_environment()) {
        (true, _) => tr!("Saved in your Keychain. Type to use another.").to_owned(),
        (_, Some(_)) => tr!("Taken from {}. Type to use another.", variable),
        _ => tr!("Paste your API key").into(),
    };
    let text = accounts.keys.entry(provider).or_default();
    let field = look::entry(text).password(true).hint_text(hint).desired_width(f32::INFINITY);
    let changed = ui.add(field).changed();
    let typed = !text.trim().is_empty();
    ui.horizontal(|ui| {
        #[cfg(target_os = "macos")]
        {
            if ui.add_enabled(typed, look::primary(tr!("Save in Keychain"))).clicked() {
                asks.push(Cmd::SaveKey(provider));
            }
            if saved && ui.button(tr!("Remove saved key")).clicked() {
                asks.push(Cmd::ForgetKey(provider));
            }
        }
        if !typed && !saved && ui.button(tr!("Get a key")).on_hover_text(page).clicked() {
            asks.push(Cmd::Open(page));
        }
        if typed {
            ui.label(look::small(tr!("Works until you quit, also without saving")));
        }
    });
    if changed {
        accounts.forget_models(provider);
        accounts.notes.remove(&provider);
    }
    accounts.has_key(provider)
}

fn choose(ui: &mut Ui, accounts: &mut Accounts, provider: Provider, chosen: &mut Settings, asks: &mut Vec<Cmd>) {
    let now = chosen.model(provider);
    let list = match accounts.models.get(&provider) {
        Some(Some(Ok(list))) => list,
        Some(None) => {
            ui.spinner();
            return;
        }
        other => {
            if let Some(Some(Err(e))) = other {
                ui.add(Label::new(RichText::new(said(e)).color(look::bad())).wrap());
            }
            ui.horizontal(|ui| {
                if ui.button(tr!("Load the list of models")).clicked() {
                    asks.push(Cmd::Load(provider));
                    accounts.models.insert(provider, None);
                }
                if provider == Provider::Ollama && ui.button(tr!("Get Ollama")).clicked() {
                    asks.push(Cmd::Open(OLLAMA_PAGE));
                }
            });
            return;
        }
    };
    if list.len() > MANY {
        let hint = tr!("Search {} models", list.len());
        ui.add(look::entry(&mut accounts.find).hint_text(hint).desired_width(f32::INFINITY));
    }
    let words = accounts.find.trim().to_lowercase();
    let mut all: Vec<Model> = vec![];
    if provider == Provider::Codex && words.is_empty() {
        let about = tr!("The one OpenAI recommends for Codex at the time").into();
        all.push(Model { id: String::new(), name: tr!("Chosen by Codex").into(), about });
    }
    // A model the list no longer has must not look as if nothing were chosen.
    if !now.is_empty() && words.is_empty() && !list.iter().any(|m| m.id == now) {
        all.push(Model { id: now.clone(), name: now.clone(), about: tr!("Not in the list of this account").into() });
    }
    let fits = |m: &&Model| format!("{} {}", m.name, m.id).to_lowercase().contains(&words);
    all.extend(list.iter().filter(fits).cloned());
    if all.is_empty() {
        ui.label(look::small(tr!("No model with this name.")));
    }
    // The same for all, which the list needs to know which ones are in view.
    let height = if all.iter().any(|m| !m.about.is_empty()) { 48. } else { 32. };
    let area = ScrollArea::vertical().id_salt(("models", provider)).max_height((height + 4.) * 5.5);
    area.auto_shrink([false, true]).show_rows(ui, height, all.len(), |ui, rows| {
        ui.spacing_mut().item_spacing.y = 4.;
        for model in &all[rows] {
            let about = if model.about.is_empty() && height > 32. { &model.id } else { &model.about };
            ui.allocate_ui(Vec2::new(ui.available_width() - 10., height), |ui| {
                if look::menu_row(ui, None, &model.name, about, model.id == now).clicked() {
                    chosen.choose_model(provider, &model.id);
                }
            });
        }
    });
}

fn general(ui: &mut Ui, shell: &mut Shell, chosen: &mut Settings) {
    ui.label(look::title(tr!("General"), 18.));
    language(ui, chosen);
    ui.horizontal(|ui| {
        ui.label(tr!("Chat"));
        chat::modes(ui, &mut chosen.chat);
    });
    #[cfg(target_os = "macos")]
    {
        let mut on = shell.at_login;
        if switch(
            ui,
            &mut on,
            tr!("Start at login"),
            tr!("9Flow starts with the computer, without a window, so that scheduled flows run."),
        ) {
            shell.cmds.push(Ask::StartAtLogin(on));
        }
        let mut awake = !chosen.let_sleep;
        let about = tr!("Only while one runs. Closing the lid still puts a laptop to sleep.");
        switch(ui, &mut awake, tr!("Keep the computer awake while a flow runs"), about);
        chosen.let_sleep = !awake;
    }
    #[cfg(not(target_os = "macos"))]
    let _ = shell;
    let about = tr!(
        "Pages load faster. Uses the lists of easylist.to, which 9Flow gets from there every four days. Turn it off if \
                 a site does not work."
    );
    switch(ui, &mut chosen.block_ads, tr!("Block ads and trackers"), about);
    ui.add_space(10.);
    ui.horizontal(|ui| {
        ui.label(tr!("Wait between two pages of one site"));
        let mut gap = chosen.page_gap();
        if ui.add(egui::DragValue::new(&mut gap).range(0..=60).suffix(" s")).changed() {
            chosen.page_gap = Some(gap);
        }
    });
    let about = tr!(
        "Counted for each site, over all tabs. More is kinder to the site, and it is less likely to turn you away."
    );
    ui.add(Label::new(look::small(about)).wrap());
    ui.add_space(10.);
    ui.horizontal(|ui| {
        ui.label(tr!("Keep the history for"));
        let mut keep = chosen.keep_runs();
        let name = |days: u32| if days == 0 { tr!("ever").into() } else { tr!("{} days", days) };
        ComboBox::from_id_salt("keep runs").selected_text(name(keep)).show_ui(ui, |ui| {
            for days in [7, 30, 90, 365, 0] {
                if ui.selectable_value(&mut keep, days, name(days)).changed() {
                    chosen.keep_runs = Some(days);
                }
            }
        });
    });
    let about = tr!(
        "Older runs and their pictures are deleted, at the start and once a day. Reports stay. So does the last run of \
                 each flow that worked, because the next one may build on it."
    );
    ui.add(Label::new(look::small(about)).wrap());
}

fn language(ui: &mut Ui, chosen: &mut Settings) {
    let now = chosen.language.clone().unwrap_or("en".into());
    let computer = tr!("The computer's language");
    let name = lang::ALL.iter().find(|(code, ..)| *code == now).map_or(computer, |(_, name, _)| name);
    ui.add_space(6.);
    ui.horizontal(|ui| {
        ui.label(tr!("Language"));
        ComboBox::from_id_salt("language").width(180.).selected_text(name).show_ui(ui, |ui| {
            for (code, name) in lang::ALL.iter().map(|(code, name, _)| (*code, *name)).chain([("computer", computer)]) {
                if ui.selectable_label(now == code, name).clicked() {
                    chosen.language = Some(code.into()).filter(|c| c != "en");
                }
            }
        });
    });
    ui.add(Label::new(look::small(tr!("Of 9Flow itself. The AI answers in the language you write in."))).wrap());
}

fn agents(ui: &mut Ui, chosen: &mut Settings) {
    ui.label(look::title(tr!("Other agents"), 18.));
    ui.add(Label::new(tr!("What agents outside 9Flow may do, such as Claude Code or Codex on this computer.")).wrap());
    let about = tr!("Otherwise 9Flow asks you the first time each one comes, every time 9Flow starts.");
    switch(ui, &mut chosen.agents_always, tr!("Let agents on this computer in without asking"), about);
    let about = tr!("Only flows that worked in a test since their last change.");
    switch(ui, &mut chosen.agents_schedule, tr!("Let them schedule flows without asking"), about);
}

/// Returns whether it was changed.
fn switch(ui: &mut Ui, on: &mut bool, name: &str, about: &str) -> bool {
    ui.add_space(8.);
    let changed = look::check(ui, on, name).changed();
    ui.horizontal(|ui| {
        ui.add_space(18.);
        ui.add(Label::new(look::small(about)).wrap());
    });
    changed
}
