//! What a new tab shows: a place to search, and the flows of the bot whose tab it is. Drawn by 9Flow, not a website, so it
//! needs no network and no page can read it.

use egui::{
    Align, FontId, Frame, Key, Layout, Rect, ScrollArea, Sense, Stroke, TextEdit, Ui, UiBuilder, Vec2, pos2, vec2,
};

use crate::chat;
use crate::lang::tr;
use crate::look::{self, Icon};
use crate::tab::Tab;
use crate::ui::{Cmd, Shell, Side, flow_row};

const COLUMN: f32 = 640.;

pub fn draw(ui: &mut Ui, shell: &mut Shell, tabs: &[Tab], area: Rect) {
    ui.painter().rect_filled(area, 0., look::panel());
    let width = COLUMN.min(area.width() - 48.);
    ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.add_space((area.height() * 0.13).max(24.));
            ui.vertical_centered(|ui| {
                ui.set_max_width(width);
                let (rect, _) = ui.allocate_exact_size(vec2(84., 84.), Sense::hover());
                let whole = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
                ui.painter().image(chat::logo(ui.ctx()).id(), rect, whole, egui::Color32::WHITE);
                ui.add_space(22.);
                search(ui, shell, width);
                ui.add_space(34.);
                ui.with_layout(Layout::top_down(Align::Min), |ui| flows(ui, shell, tabs));
            });
        });
    });
}

/// In the view of all tabs.
pub fn tile(ui: &Ui, rect: Rect) {
    ui.painter().rect_filled(rect, 0., look::panel());
    let logo = Rect::from_center_size(rect.center(), Vec2::splat(rect.height() * 0.3));
    let whole = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
    ui.painter().image(chat::logo(ui.ctx()).id(), logo, whole, egui::Color32::WHITE);
}

fn search(ui: &mut Ui, shell: &mut Shell, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 50.), Sense::hover());
    let id = ui.id().with("search");
    let edge = match ui.memory(|m| m.has_focus(id)) {
        true => Stroke::new(2.0_f32, look::accent()),
        false => Stroke::new(1.0_f32, look::line()),
    };
    ui.painter().rect(rect, 25., look::field(), edge, egui::StrokeKind::Inside);
    Icon::Search.paint(ui.painter(), pos2(rect.left() + 27., rect.center().y), 21., look::muted());
    let edit = TextEdit::singleline(&mut shell.home_text)
        .id(id)
        .font(FontId::proportional(16.))
        .hint_text(egui::RichText::new(tr!("Search or enter an address")).size(16.))
        .frame(Frame::NONE)
        .vertical_align(Align::Center);
    let inner = Rect::from_min_max(rect.min + vec2(48., 0.), rect.max - vec2(20., 0.));
    let field = look::at(ui, inner).add_sized(inner.size(), edit);
    if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !shell.home_text.trim().is_empty() {
        shell.cmds.push(Cmd::Go(std::mem::take(&mut shell.home_text)));
    }
}

fn flows(ui: &mut Ui, shell: &mut Shell, tabs: &[Tab]) {
    let Ok(bots) = &shell.bots else { return };
    let mine: Vec<_> =
        shell.flows.iter().filter(|(path, flow)| flow.is_ok() && bots.of(path).id == shell.bot).cloned().collect();
    let name = bots.get(&shell.bot).map(|b| b.name.clone()).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label(look::title(
            if bots.all.len() > 1 { tr!("Flows of {}", name) } else { tr!("Your flows").into() },
            14.,
        ));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !mine.is_empty() && ui.link(tr!("Teach a new flow")).clicked() {
                shell.chat.teach();
            }
        });
    });
    if mine.is_empty() {
        ui.label(tr!("Open a website and tell 9Flow what to do there. It shows you each step, and repeats them whenever you like."));
        ui.add_space(4.);
        if ui.add(look::primary(tr!("Teach the first flow")).min_size(Vec2::new(0., 32.))).clicked() {
            shell.chat.teach();
        }
        return;
    }
    for (path, flow) in &mine {
        ui.separator();
        let Ok(flow) = flow else { continue };
        if flow_row(ui, shell, tabs, path, flow, false) {
            shell.side = Some(Side::Flows);
            shell.detail = Some(path.clone());
        }
    }
}
