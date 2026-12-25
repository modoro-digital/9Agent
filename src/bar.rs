//! The top of the window: tabs beside macOS's own window buttons, the address, the menus, and notes to the person.

use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use egui::{
    Color32, CornerRadius, FontId, Frame, Key, Margin, Panel, Popup, PopupCloseBehavior, Rect, Sense, Stroke, TextEdit,
    Ui, WidgetInfo, WidgetType, pos2, vec2,
};
use servo::LoadStatus;
use url::Url;

use crate::bots_ui;
use crate::editor;
use crate::lang::{said, t, tr};
use crate::look::{self, AGENTS, Icon, icon_button, menu_row};
use crate::tab::{State, Tab};
use crate::ui::{Cmd, Shell, Side, approval};

/// Also where macOS's window buttons are centered, see `title_bar.rs`.
pub const STRIP: f32 = 42.;
const TAB: f32 = 34.;
const TAB_MAX: f32 = 220.;
const TAB_MIN: f32 = 64.;
const CURVE: f32 = 10.;

/// Where the window can be taken hold of: the strip, but not what is on it.
#[derive(Default)]
pub struct Grip {
    strip: Option<Rect>,
    taken: Vec<Rect>,
}

impl Grip {
    pub fn has(&self, at: egui::Pos2) -> bool {
        self.strip.is_some_and(|r| r.contains(at)) && !self.taken.iter().any(|r| r.contains(at))
    }
}

pub fn tabs(ui: &mut Ui, shell: &mut Shell, tabs: &[Tab]) {
    let frame = Frame::new().fill(look::strip());
    Panel::top("tabs").frame(frame).show_separator_line(false).exact_size(STRIP).show_inside(ui, |ui| {
        let strip = ui.max_rect();
        shell.grip = Grip { strip: Some(strip), taken: vec![] };
        let left = strip.left() + if shell.window_buttons { 86. } else { 12. };
        let room = strip.right() - left - 60.;
        let width = (room / tabs.len().max(1) as f32).clamp(TAB_MIN, TAB_MAX);
        let in_view = (!shell.grid && !shell.editing_flow && !shell.covered()).then_some(shell.active);
        let front = |t: &Tab| in_view == Some(t.id);
        let mut cmds = vec![];
        for (ix, tab) in tabs.iter().enumerate() {
            let at = pos2(left + ix as f32 * width, strip.bottom() - TAB);
            let rect = Rect::from_min_size(at, vec2(width, TAB));
            shell.grip.taken.push(rect);
            // Between two tabs that are both in the back.
            let line = ix > 0 && !front(tab) && !front(&tabs[ix - 1]);
            one_tab(ui, shell, tab, ix, rect, front(tab), line, &mut cmds);
        }
        shell.cmds.extend(cmds);
        let at = pos2(left + tabs.len() as f32 * width + 8., strip.bottom() - TAB + 3.);
        let rect = Rect::from_min_size(at, vec2(28., 28.));
        shell.grip.taken.push(rect);
        if icon_button(&mut look::at(ui, rect), Icon::Plus, 28., false, tr!("New tab")).clicked() {
            shell.cmds.push(Cmd::NewTab);
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn one_tab(ui: &mut Ui, shell: &Shell, tab: &Tab, ix: usize, rect: Rect, front: bool, line: bool, cmds: &mut Vec<Cmd>) {
    let response = ui.interact(rect, ui.id().with(("tab", tab.id)), Sense::click());
    let title = tab.title();
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, front, &title));
    let p = ui.painter();
    let top = CornerRadius { nw: 10, ne: 10, sw: 0, se: 0 };
    if front {
        p.rect_filled(rect, top, look::panel());
        // The foot of the tab runs out into the toolbar.
        for (x, center) in [(rect.left() - CURVE, rect.left() - CURVE), (rect.right(), rect.right() + CURVE)] {
            let corner = Rect::from_min_size(pos2(x, rect.bottom() - CURVE), vec2(CURVE, CURVE));
            let p = p.with_clip_rect(corner);
            p.rect_filled(corner, 0., look::panel());
            p.circle_filled(pos2(center, corner.top()), CURVE, look::strip());
        }
    } else if response.hovered() {
        p.rect_filled(rect.shrink2(vec2(2., 3.)), 8., look::panel().gamma_multiply(0.45));
    } else if line {
        let x = rect.left();
        p.line_segment(
            [pos2(x, rect.center().y - 7.), pos2(x, rect.center().y + 7.)],
            Stroke::new(1.0_f32, look::muted().gamma_multiply(0.4)),
        );
    }
    let middle = rect.center().y;
    let picture = Rect::from_center_size(pos2(rect.left() + 20., middle), vec2(16., 16.));
    if tab.webview.load_status() != LoadStatus::Complete {
        let turn = ui.input(|i| i.time) as f32 * 6.;
        let arc = (0..=16).map(|i| picture.center() + 6.5 * egui::Vec2::angled(turn + i as f32 * 0.25)).collect();
        p.add(egui::Shape::line(arc, Stroke::new(2.0_f32, look::link())));
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    } else if let Some(icon) = &tab.icon {
        let whole = Rect::from_min_max(egui::Pos2::ZERO, pos2(1., 1.));
        p.image(icon.id(), picture, whole, Color32::WHITE);
    } else if tab.is_home() {
        look::bot(p, picture.center(), 17., AGENTS[0]);
    } else {
        Icon::Globe.paint(p, picture.center(), 17., look::muted());
    }
    let bots = shell.bots.as_ref().ok().filter(|b| b.all.len() > 1);
    if let Some(bots) = bots
        && !tab.is_home()
    {
        // Whose sign-ins this tab has.
        let floor = if front { look::panel() } else { look::strip() };
        p.circle(
            picture.right_bottom() - vec2(1., 1.),
            4.5,
            bots_ui::color(bots, &tab.bot),
            Stroke::new(1.5_f32, floor),
        );
    }
    let mut right = rect.right() - 8.;
    if front || response.contains_pointer() || rect.width() > 110. {
        let close = Rect::from_center_size(pos2(right - 9., middle), vec2(20., 20.));
        right -= 24.;
        if icon_button(&mut look::at(ui, close), Icon::Close, 20., false, tr!("Close tab")).clicked() {
            cmds.push(Cmd::Close(tab.id));
        }
    }
    if let Some(agent) = tab.agent.as_ref().filter(|a| !a.state.is_over()) {
        let color = if tab.waits_for_person() { look::warn() } else { AGENTS[ix % AGENTS.len()] };
        Icon::Cursor.paint(ui.painter(), pos2(right - 8., middle), 16., color);
        ui.interact(
            Rect::from_center_size(pos2(right - 8., middle), vec2(18., 18.)),
            response.id.with("agent"),
            Sense::hover(),
        )
        .on_hover_text(tr!("{} works here", agent.name));
        right -= 20.;
    }
    let color = if front { look::ink() } else { look::muted() };
    let start = picture.right() + 9.;
    look::line_of_text(ui, pos2(start, middle), right - start - 2., &title, FontId::proportional(13.), color);
    let bot = bots.and_then(|b| b.get(&tab.bot)).map(|b| tr!("\nBot: {}", b.name)).unwrap_or_default();
    if response.on_hover_text(format!("{title}{bot}")).clicked() {
        cmds.push(Cmd::Select(tab.id));
    }
}

pub fn toolbar(ui: &mut Ui, shell: &mut Shell, tabs: &[Tab]) {
    let Some(tab) = tabs.iter().find(|t| t.id == shell.active) else { return };
    let frame = Frame::new().fill(look::panel()).inner_margin(Margin::symmetric(10, 6));
    Panel::top("toolbar").frame(frame).show_inside(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            for (icon, on, about, cmd) in [
                (Icon::Back, tab.webview.can_go_back(), tr!("Back"), Cmd::Back),
                (Icon::Forward, tab.webview.can_go_forward(), tr!("Forward"), Cmd::Forward),
                (Icon::Reload, true, tr!("Load again"), Cmd::Reload),
            ] {
                if ui.add_enabled_ui(on, |ui| icon_button(ui, icon, 32., false, about)).inner.clicked() {
                    shell.cmds.push(cmd);
                }
            }
            address(ui, shell, tab);
            let flows = shell.side == Some(Side::Flows);
            if icon_button(ui, Icon::Flows, 32., flows, tr!("Flows")).clicked() {
                shell.side = (!flows).then_some(Side::Flows);
            }
            if icon_button(ui, Icon::AllTabs, 32., shell.grid, tr!("See all tabs at once")).clicked() {
                // From the history or the settings it leads to the tabs, whatever was open before.
                shell.grid = shell.covered() || !shell.grid;
                shell.uncover();
            }
            let more = icon_button(ui, Icon::More, 32., false, tr!("More"));
            menu(&more, 230.).show(|ui| {
                let go = |ui: &mut Ui, name: &str| menu_row(ui, None, name, "", false).clicked();
                if go(ui, tr!("New tab")) {
                    shell.cmds.push(Cmd::NewTab);
                }
                if go(ui, tr!("Build a flow by hand")) {
                    shell.cmds.push(Cmd::Edit(editor::Cmd::Open(None)));
                }
                if go(ui, tr!("History")) {
                    shell.uncover();
                    shell.history = Some(Default::default());
                }
                ui.separator();
                if go(ui, tr!("Settings")) {
                    shell.uncover();
                    shell.preferences = Some(Default::default());
                    shell.side = None;
                }
            });
            avatar(ui, shell);
        });
    });
}

fn menu(button: &egui::Response, width: f32) -> Popup<'_> {
    Popup::menu(button).width(width).gap(6.).close_behavior(PopupCloseBehavior::CloseOnClick)
}

/// An address as it stands there while nobody types. Never with a name before the site: `https://bank.com@evil.com` leads
/// to evil.com.
fn shown(url: &Url) -> String {
    let mut url = url.clone();
    let _ = (url.set_username(""), url.set_password(None));
    let text = url.to_string();
    text.strip_prefix("https://").unwrap_or(&text).trim_end_matches('/').to_owned()
}

/// Where the site is in what `shown` returns.
fn host_in(text: &str) -> std::ops::Range<usize> {
    let start = text.find("://").filter(|at| !text[..*at].contains(['/', '?', '#'])).map_or(0, |at| at + 3);
    let end = text[start..].find(['/', '?', '#']).map_or(text.len(), |at| start + at);
    start..end
}

/// The address with room for the buttons to its right.
fn address(ui: &mut Ui, shell: &mut Shell, tab: &Tab) {
    let url = tab.webview.url().filter(|_| !tab.is_home());
    if !shell.editing {
        // Without what is the same for every site.
        shell.location = url.as_ref().map(shown).unwrap_or_default();
    }
    ui.add_space(4.);
    let width = ui.available_width() - 4. * 36. - 8.;
    let (rect, _) = ui.allocate_exact_size(vec2(width, 32.), Sense::hover());
    let edge = if shell.editing { Stroke::new(2.0_f32, look::accent()) } else { Stroke::NONE };
    ui.painter().rect(rect, 16., look::field(), edge, egui::StrokeKind::Inside);
    let icon = match url.as_ref().map(|u| u.scheme()) {
        _ if shell.editing => Icon::Search,
        Some("https") => Icon::Lock,
        Some(_) => Icon::Globe,
        None => Icon::Search,
    };
    icon.paint(ui.painter(), pos2(rect.left() + 19., rect.center().y), 16., look::muted());
    let inner = Rect::from_min_max(rect.min + vec2(33., 0.), rect.max - vec2(14., 0.));
    let editing = shell.editing;
    // The site stands out, because it says where one is.
    let mut paint = |ui: &Ui, text: &dyn egui::TextBuffer, _: f32| {
        let text = text.as_str();
        let host = if editing { 0..text.len() } else { host_in(text) };
        let font = FontId::proportional(13.5);
        let mut job = LayoutJob::default();
        for (part, color) in [
            (&text[..host.start], look::muted()),
            (&text[host.clone()], look::ink()),
            (&text[host.end..], look::muted()),
        ] {
            job.append(part, 0., TextFormat::simple(font.clone(), color));
        }
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let edit = TextEdit::singleline(&mut shell.location)
        .id_salt("address")
        .hint_text(tr!("Search or enter an address"))
        .frame(Frame::NONE)
        .vertical_align(egui::Align::Center)
        .layouter(&mut paint);
    let field = look::at(ui, inner).add_sized(inner.size(), edit);
    if std::mem::take(&mut shell.focus_location) {
        field.request_focus();
    }
    if field.gained_focus() {
        // Whole and chosen, so that typing replaces it and copying takes all of it.
        shell.location = url.map(|u| u.to_string()).unwrap_or_default();
        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), field.id) {
            let end = CCursor::new(shell.location.chars().count());
            state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), end)));
            state.store(ui.ctx(), field.id);
        }
    }
    // Not `has_focus`, which is false while another app is in front, and the typed text would be gone.
    shell.editing = ui.memory(|m| m.has_focus(field.id));
    if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
        shell.cmds.push(Cmd::Go(shell.location.clone()));
    }
    ui.add_space(4.);
}

/// The bot of the tab in front, where other browsers have the person's picture.
fn avatar(ui: &mut Ui, shell: &mut Shell) {
    let (rect, button) = ui.allocate_exact_size(vec2(32., 32.), Sense::click());
    let Ok(bots) = &shell.bots else {
        look::bot(ui.painter(), rect.center(), 26., look::muted());
        return;
    };
    let name = bots.get(&shell.bot).map(|b| b.name.clone()).unwrap_or_default();
    button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tr!("Bot: {}", name)));
    if button.hovered() {
        ui.painter().circle_filled(rect.center(), 16., look::raised());
    }
    look::bot(ui.painter(), rect.center(), 26., bots_ui::color(bots, &shell.bot));
    let mut asked = vec![];
    menu(&button, 290.).show(|ui| {
        for bot in &bots.all {
            let count = shell.flows.iter().filter(|(path, _)| bots.of(path).id == bot.id).count();
            let about = match count {
                0 => tr!("No flows yet").to_owned(),
                1 => tr!("1 flow").to_owned(),
                n => tr!("{} flows", n),
            };
            let on = bot.id == shell.bot;
            if menu_row(ui, Some(bots_ui::color(bots, &bot.id)), &bot.name, &about, on).clicked() && !on {
                shell.bot_form = Default::default();
                asked.push(bots_ui::Cmd::Choose(bot.id.clone()));
            }
        }
        ui.separator();
        let about = tr!("It has sign-ins of its own, for another account or another job");
        if menu_row(ui, None, tr!("New bot"), "", false).on_hover_text(about).clicked() {
            asked.push(bots_ui::Cmd::Add);
            shell.side = Some(Side::Bot);
        }
        #[cfg(target_os = "macos")]
        if menu_row(ui, None, tr!("Add a bot from a file"), "", false).clicked() {
            asked.push(bots_ui::Cmd::ChooseFile);
        }
        if menu_row(ui, None, &tr!("Manage {}", name), "", false).clicked() {
            shell.side = Some(Side::Bot);
        }
    });
    shell.cmds.extend(asked.into_iter().map(Cmd::Bots));
    button.on_hover_text(tr!("Bot: {}", name));
}

/// Under the toolbar, whether or not a panel is open: what went wrong, and what only the person can answer.
pub fn notes(ui: &mut Ui, shell: &mut Shell, tabs: &[Tab]) {
    // An agent that has given up needs no answer.
    shell.questions.retain(|q| !q.reply.is_closed());
    let mut cmds = vec![];
    if let Some(notice) = &shell.notice
        && note(ui, "notice", look::bad(), &said(notice), |ui| {
            icon_button(ui, Icon::Close, 22., false, tr!("Hide")).clicked()
        })
    {
        shell.notice = None;
    }
    for (ix, question) in shell.questions.iter().enumerate() {
        note(ui, ("question", ix), look::warn(), &said(&question.text), |ui| {
            for (n, option) in question.options.iter().map(|o| t(o)).enumerate() {
                let button = if n == 0 { look::primary(option) } else { egui::Button::new(option) };
                if ui.add(button).clicked() {
                    cmds.push(Cmd::Reply(ix, n));
                }
            }
        });
    }
    for tab in tabs.iter().filter(|t| shell.teach.tab != Some(t.id)) {
        let Some(agent) = &tab.agent else { continue };
        let (State::NeedsPerson(what) | State::Approval(what)) = &agent.state else { continue };
        note(ui, ("waits", tab.id), look::warn(), &format!("{}: {}", agent.name, said(what)), |ui| {
            if (tab.id != shell.active || shell.editing_flow) && ui.button(tr!("Show the tab")).clicked() {
                cmds.push(Cmd::Select(tab.id));
            }
            match &agent.state {
                State::Approval(_) => approval(ui, tab, &mut cmds),
                _ => {
                    if ui.add(look::primary(tr!("Continue"))).clicked() {
                        cmds.push(Cmd::Answer(tab.id, true));
                    }
                }
            }
        });
    }
    shell.cmds.extend(cmds);
}

fn note<R>(ui: &mut Ui, id: impl std::hash::Hash, color: Color32, text: &str, buttons: impl FnOnce(&mut Ui) -> R) -> R {
    let fill = look::panel().lerp_to_gamma(color, 0.13);
    let frame = Frame::new().fill(fill).inner_margin(Margin::symmetric(16, 8));
    let id = egui::Id::new(("note", egui::Id::new(id)));
    let panel = Panel::top(id).frame(frame).show_inside(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(text);
            buttons(ui)
        })
        .inner
    });
    panel.inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_shows_the_site_one_is_really_on() {
        for (url, text, host) in [
            ("https://bank.com@evil.com/a", "evil.com/a", "evil.com"),
            ("https://bank.com:pw@evil.com/", "evil.com", "evil.com"),
            ("http://a.com/x?to=https://bank.com", "http://a.com/x?to=https://bank.com", "a.com"),
            ("https://a.com/?u=https://bank.com/b", "a.com/?u=https://bank.com/b", "a.com"),
        ] {
            let seen = shown(&Url::parse(url).unwrap());
            assert_eq!((seen.as_str(), &seen[host_in(&seen)]), (text, host));
        }
    }
}
