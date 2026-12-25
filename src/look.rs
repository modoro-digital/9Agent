//! How 9Flow looks: colors for a light and a dark system, macOS's own font, icons, and the bots' pictures.
//!
//! The frame is meant to be as quiet and familiar as in other browsers. Violet and blue mark what a person can start or what
//! an agent does. Left out: a setting for light or dark, because 9Flow follows the system; and dark websites, because the
//! engine then writes in white on the white floor of every page that names no colors.

use crate::lang::tr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use egui::epaint::CubicBezierShape;
use egui::epaint::text::VariationCoords;
use egui::{
    Align2, Button, Color32, CornerRadius, FontData, FontFamily, FontId, Margin, Painter, Pos2, Rect, Response,
    RichText, Sense, Shadow, Shape, Stroke, StrokeKind, TextEdit, Theme, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};

/// One window, so one answer for all of it. Set at the start of each frame.
static DARK: AtomicBool = AtomicBool::new(false);

/// Told apart by hue, all within violet to cyan. Good on light and dark.
pub const AGENTS: [Color32; 5] = [
    Color32::from_rgb(106, 72, 245),
    Color32::from_rgb(47, 128, 237),
    Color32::from_rgb(192, 75, 224),
    Color32::from_rgb(14, 154, 190),
    Color32::from_rgb(91, 84, 176),
];

/// Under what floats over the page.
pub const SHADOW: Shadow =
    Shadow { offset: [0, 6], blur: 28, spread: 0, color: Color32::from_rgba_premultiplied(0, 0, 0, 56) };

macro_rules! colors {
    ($($(#[$about:meta])* $name:ident $light:literal $dark:literal;)*) => {$(
        $(#[$about])*
        pub fn $name() -> Color32 {
            let [_, r, g, b] = u32::to_be_bytes(if DARK.load(Ordering::Relaxed) { $dark } else { $light });
            Color32::from_rgb(r, g, b)
        }
    )*};
}

colors! {
    /// Behind the tabs.
    strip 0xDEDBF2 0x111118;
    /// The tab in front, the toolbar and the panels, which belong together.
    panel 0xFBFAFF 0x23232D;
    /// What one types into, and the floor under cards.
    field 0xEFEDF9 0x17171E;
    card 0xFFFFFF 0x2A2A35;
    /// Buttons, and rows under the pointer.
    raised 0xE9E6F8 0x343441;
    /// Raised, under the pointer.
    lifted 0xDDD8F5 0x424252;
    /// The edge of a check box.
    mark 0xA9A2D6 0x6A6A80;
    line 0xE2DFF1 0x363643;
    ink 0x1D1A3A 0xEFEFF6;
    muted 0x68658A 0xA3A3B5;
    accent 0x5B3DF0 0x8468FF;
    /// The accent as text, readable on panels.
    link 0x5B3DF0 0xA694FF;
    sky 0x2F80ED 0x5B9DF5;
    warn 0x9A5700 0xFFC45C;
    good 0x0F7D56 0x5FD6A4;
    bad 0xC02A45 0xFF7A8C;
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn title(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(bold(size)).color(ink())
}

pub fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).size(12.).color(muted())
}

/// The one thing to do here.
pub fn primary(text: impl Into<String>) -> Button<'static> {
    Button::new(RichText::new(text).color(Color32::WHITE)).fill(accent())
}

fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    // egui's own font lacks Vietnamese letters. Windows has two files, macOS one with every weight in it.
    let system = [
        ("/System/Library/Fonts/SFNS.ttf", "/System/Library/Fonts/SFNS.ttf"),
        (r"C:\Windows\Fonts\segoeui.ttf", r"C:\Windows\Fonts\seguisb.ttf"),
    ];
    let bold = FontFamily::Name("bold".into());
    let rest = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    fonts.families.insert(bold.clone(), rest);
    for (regular, heavy) in system {
        let (Some(a), Some(b)) = (font_file(regular), font_file(heavy)) else { continue };
        for (name, bytes, weight, family) in
            [("system", a, 400., FontFamily::Proportional), ("system bold", b, 600., bold.clone())]
        {
            let mut data = FontData::from_static(bytes);
            data.tweak.coords = VariationCoords::new([(b"wght", weight), (b"opsz", 17.)]);
            fonts.font_data.insert(name.into(), Arc::new(data));
            fonts.families.entry(family).or_default().insert(0, name.into());
        }
        break;
    }
    fonts
}

/// Mapped and not read, because macOS's font is 8 MB and only a little of it is used.
fn font_file(path: &str) -> Option<&'static [u8]> {
    let file = std::fs::File::open(path).ok()?;
    // SAFETY: a file of the system, which replaces and never changes it. It stays mapped until 9Flow ends.
    let map = unsafe { memmap2::Mmap::map(&file) }.ok()?;
    Some(Box::leak(Box::new(map)))
}

pub fn start(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(egui::ThemePreference::System);
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    for theme in [Theme::Light, Theme::Dark] {
        DARK.store(theme == Theme::Dark, Ordering::Relaxed);
        ctx.style_mut_of(theme, |s| {
            s.spacing.item_spacing = vec2(8., 7.);
            s.spacing.button_padding = vec2(11., 6.);
            s.spacing.interact_size.y = 28.;
            s.spacing.icon_width = 16.;
            s.spacing.menu_margin = Margin::same(8);
            let v = &mut s.visuals;
            v.popup_shadow = SHADOW;
            v.window_shadow = SHADOW;
            v.panel_fill = panel();
            v.window_fill = card();
            v.window_stroke = Stroke::new(1.0_f32, line());
            v.window_corner_radius = CornerRadius::same(14);
            v.menu_corner_radius = CornerRadius::same(14);
            v.extreme_bg_color = field();
            v.faint_bg_color = field();
            v.hyperlink_color = link();
            v.warn_fg_color = warn();
            v.error_fg_color = bad();
            v.selection.bg_fill = accent();
            v.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
            v.widgets.noninteractive.fg_stroke.color = ink();
            v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, line());
            for (w, fill) in [
                (&mut v.widgets.inactive, raised()),
                (&mut v.widgets.hovered, lifted()),
                (&mut v.widgets.active, lifted()),
                (&mut v.widgets.open, raised()),
            ] {
                w.weak_bg_fill = fill;
                // Of radio buttons and sliders, which have no edge of their own.
                w.bg_fill = mark();
                w.bg_stroke = Stroke::NONE;
                w.fg_stroke.color = ink();
                w.corner_radius = CornerRadius::same(8);
                w.expansion = 0.;
            }
        });
    }
}

/// Takes over whether the system is dark now.
pub fn begin(ctx: &egui::Context) {
    DARK.store(ctx.theme() == Theme::Dark, Ordering::Relaxed);
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Back,
    Forward,
    Reload,
    Lock,
    Search,
    Plus,
    Close,
    Flows,
    AllTabs,
    More,
    Play,
    Stop,
    Right,
    Down,
    Check,
    Cursor,
    Globe,
}

impl Icon {
    /// Drawn on a grid of 20 by 20 with one kind of line, so that they look like one set.
    pub fn paint(self, painter: &Painter, center: Pos2, size: f32, color: Color32) {
        let k = size / 20.;
        let at = |x: f32, y: f32| center + vec2(x - 10., y - 10.) * k;
        let pen = Stroke::new((1.6 * k).max(1.2), color);
        let line = |points: &[(f32, f32)]| {
            let points: Vec<_> = points.iter().map(|(x, y)| at(*x, *y)).collect();
            // Round ends and corners.
            for p in &points {
                painter.circle_filled(*p, pen.width / 2., color);
            }
            painter.add(Shape::line(points, pen));
        };
        let arc = |x: f32, y: f32, r: f32, from: f32, to: f32| {
            let steps = 24;
            let point = |i: i32| at(x, y) + r * k * Vec2::angled(from + (to - from) * i as f32 / steps as f32);
            painter.add(Shape::line((0..=steps).map(point).collect(), pen));
        };
        let frame = |x: f32, y: f32, w: f32, h: f32, r: f32| {
            let rect = Rect::from_min_max(at(x, y), at(x + w, y + h));
            painter.rect_stroke(rect, r * k, pen, StrokeKind::Middle);
        };
        let curve = |p: [(f32, f32); 4]| {
            let points = p.map(|(x, y)| at(x, y));
            painter.add(CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, pen));
        };
        match self {
            Self::Back => line(&[(12., 4.5), (6.5, 10.), (12., 15.5)]),
            Self::Forward => line(&[(8., 4.5), (13.5, 10.), (8., 15.5)]),
            Self::Right => line(&[(7.5, 5.), (12.5, 10.), (7.5, 15.)]),
            Self::Down => line(&[(5., 7.5), (10., 12.5), (15., 7.5)]),
            Self::Reload => {
                arc(10., 10.4, 5.6, 0.1, 5.45);
                line(&[(15.9, 3.4), (15.9, 6.9), (12.4, 6.9)]);
            }
            Self::Lock => {
                frame(5., 9., 10., 7., 1.6);
                line(&[(7., 9.), (7., 6.8)]);
                line(&[(13., 9.), (13., 6.8)]);
                arc(10., 6.8, 3., std::f32::consts::PI, std::f32::consts::TAU);
            }
            Self::Search => {
                painter.circle_stroke(at(9., 9.), 5. * k, pen);
                line(&[(12.8, 12.8), (16.5, 16.5)]);
            }
            Self::Plus => {
                line(&[(10., 4.5), (10., 15.5)]);
                line(&[(4.5, 10.), (15.5, 10.)]);
            }
            Self::Close => {
                line(&[(5.5, 5.5), (14.5, 14.5)]);
                line(&[(14.5, 5.5), (5.5, 14.5)]);
            }
            Self::Flows => {
                for (x, y) in [(5., 5.), (5., 15.), (15., 10.)] {
                    painter.circle_stroke(at(x, y), 2.1 * k, pen);
                }
                curve([(7.1, 5.), (11.5, 5.), (9., 10.), (12.9, 10.)]);
                curve([(7.1, 15.), (11.5, 15.), (9., 10.), (12.9, 10.)]);
            }
            Self::AllTabs => {
                for (x, y) in [(3.5, 4.), (11., 4.), (3.5, 11.), (11., 11.)] {
                    frame(x, y, 5.5, 5., 1.2);
                }
            }
            Self::More => {
                for x in [4.5, 10., 15.5] {
                    painter.circle_filled(at(x, 10.), 1.5 * k, color);
                }
            }
            Self::Play => {
                let points = [(7., 5.), (15.5, 10.), (7., 15.)].map(|(x, y)| at(x, y)).to_vec();
                painter.add(Shape::convex_polygon(points, color, Stroke::new(1.5 * k, color)));
            }
            Self::Stop => drop(painter.rect_filled(Rect::from_min_max(at(6., 6.), at(14., 14.)), 2. * k, color)),
            Self::Check => line(&[(4.5, 10.5), (8., 14.), (15.5, 6.)]),
            Self::Cursor => {
                let points = [(4., 3.), (8.7, 17.), (16.5, 10.)].map(|(x, y)| at(x, y)).to_vec();
                painter.add(Shape::convex_polygon(points, color, Stroke::new(1.2 * k, Color32::WHITE)));
            }
            Self::Globe => {
                painter.circle_stroke(at(10., 10.), 6.5 * k, pen);
                line(&[(3.5, 10.), (16.5, 10.)]);
                curve([(10., 3.5), (6., 7.), (6., 13.), (10., 16.5)]);
                curve([(10., 3.5), (14., 7.), (14., 13.), (10., 16.5)]);
            }
        }
    }
}

/// A square button with only an icon. `about` says what it does, also to screen readers.
pub fn icon_button(ui: &mut Ui, icon: Icon, size: f32, on: bool, about: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, about));
    if on || response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, size / 4., raised());
    }
    let color = match (enabled, on) {
        (false, _) => muted().gamma_multiply(0.5),
        (_, true) => link(),
        _ if size < 24. => muted(),
        _ => ink(),
    };
    icon.paint(ui.painter(), rect.center(), (size * 0.6).max(12.), color);
    response.on_hover_text(about)
}

/// The round button that starts or stops a flow.
pub fn play_button(ui: &mut Ui, runs: bool) -> Response {
    let about = if runs { tr!("Stop") } else { tr!("Run") };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(30.), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, about));
    let strong = runs || response.hovered();
    ui.painter().circle_filled(rect.center(), 15., if strong { accent() } else { raised() });
    let icon = if runs { Icon::Stop } else { Icon::Play };
    icon.paint(ui.painter(), rect.center(), 16., if strong { Color32::WHITE } else { link() });
    response.on_hover_text(about)
}

/// The robot's face from the logo, in the bot's color.
pub fn bot(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let k = size / 26.;
    painter.circle_filled(center, size / 2., color);
    let part = |w: f32, h: f32, x: f32| Rect::from_center_size(center + vec2(x, 0.) * k, vec2(w, h) * k);
    painter.rect_filled(part(15.6, 11., 0.), 5.4 * k, Color32::WHITE);
    painter.rect_filled(part(11.6, 6.6, 0.), 3.3 * k, Color32::from_rgb(27, 22, 80));
    for x in [-2.45, 2.45] {
        painter.rect_filled(part(1.9, 3.6, x), 0.95 * k, Color32::from_rgb(139, 216, 255));
    }
}

/// A line in a menu: a picture, a name, and a word about it.
pub fn menu_row(ui: &mut Ui, picture: Option<Color32>, name: &str, about: &str, on: bool) -> Response {
    let height = if about.is_empty() { 32. } else { 48. };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, on, name));
    if on || response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 9., raised());
    }
    let mut left = rect.left() + 10.;
    if let Some(color) = picture {
        bot(ui.painter(), pos2(left + 15., rect.center().y), 30., color);
        left += 42.;
    }
    let right = rect.right() - if on { 34. } else { 10. };
    let shift = if about.is_empty() { 0. } else { 9. };
    line_of_text(ui, pos2(left, rect.center().y - shift), right - left, name, FontId::proportional(13.5), ink());
    line_of_text(ui, pos2(left, rect.center().y + 9.), right - left, about, FontId::proportional(12.), muted());
    if on {
        Icon::Check.paint(ui.painter(), pos2(rect.right() - 18., rect.center().y), 15., link());
    }
    response
}

/// A field for one line of text.
pub fn entry(text: &mut String) -> TextEdit<'_> {
    TextEdit::singleline(text).margin(Margin::symmetric(10, 7))
}

/// A check box. egui's own takes its corners from the buttons, and looks like a radio button then.
pub fn check(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    let font = FontId::proportional(13.);
    let galley = ui.painter().layout(text.to_owned(), font, ink(), ui.available_width() - 26.);
    let size = vec2(galley.size().x + 26., galley.size().y.max(26.));
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, *on, text));
    let square = Rect::from_center_size(pos2(rect.left() + 9., rect.center().y), Vec2::splat(17.));
    let near = response.hovered() || response.has_focus();
    let (fill, edge) = if *on { (accent(), accent()) } else { (card(), if near { accent() } else { mark() }) };
    ui.painter().rect(square, 5., fill, Stroke::new(1.5_f32, edge), StrokeKind::Inside);
    if *on {
        Icon::Check.paint(ui.painter(), square.center(), 14., Color32::WHITE);
    }
    ui.painter().galley(pos2(rect.left() + 26., rect.center().y - galley.size().y / 2.), galley, ink());
    response
}

/// For something at a place of its own, which must not move what comes after it.
pub fn at(ui: &mut Ui, rect: Rect) -> Ui {
    ui.new_child(egui::UiBuilder::new().max_rect(rect))
}

/// Cut off where the room ends.
pub fn line_of_text(ui: &Ui, left_middle: Pos2, width: f32, text: &str, font: FontId, color: Color32) {
    let text = egui::WidgetText::from(RichText::new(text).font(font.clone()).color(color));
    let galley = text.into_galley(ui, Some(egui::TextWrapMode::Truncate), width.max(0.), font);
    let at = Align2::LEFT_CENTER.anchor_size(left_middle, galley.size());
    ui.painter().galley(at.min, galley, color);
}
