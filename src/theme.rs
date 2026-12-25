//! Монохромная (чёрно-белая) тема и easing-функции для анимаций.

use egui::{Color32, FontId, Stroke, TextStyle, Visuals};

pub const BG: Color32 = Color32::from_rgb(0x09, 0x09, 0x09);
pub const PANEL: Color32 = Color32::from_rgb(0x11, 0x11, 0x11);
pub const PANEL2: Color32 = Color32::from_rgb(0x1a, 0x1a, 0x1a);
pub const CARD: Color32 = Color32::from_rgb(0x13, 0x13, 0x13);
pub const BORDER: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x2a);
pub const TEXT: Color32 = Color32::from_rgb(0xf2, 0xf2, 0xf2);
pub const MUTED: Color32 = Color32::from_rgb(0x9b, 0x9b, 0x9b);
pub const FAINT: Color32 = Color32::from_rgb(0x66, 0x66, 0x66);
pub const WHITE: Color32 = Color32::WHITE;
pub const BLACK: Color32 = Color32::from_rgb(0x0a, 0x0a, 0x0a);

pub fn apply(ctx: &egui::Context) {
    let mut style = egui::Style::default();
    style.visuals = Visuals::dark();
    let v = &mut style.visuals;

    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.faint_bg_color = PANEL2;
    v.extreme_bg_color = Color32::from_rgb(0x05, 0x05, 0x05);
    v.override_text_color = Some(TEXT);
    v.hyperlink_color = WHITE;
    v.selection.bg_color = WHITE;
    v.selection.stroke = Stroke::new(1.0, BLACK);
    v.window_stroke = Stroke::new(1.0, BORDER);

    let border = Stroke::new(1.0, BORDER);
    let no_stroke = Stroke::new(0.0, Color32::TRANSPARENT);

    v.widgets.noninteractive.bg_fill = PANEL;
    v.widgets.noninteractive.weak_bg_fill = CARD;
    v.widgets.noninteractive.bg_stroke = border;
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.noninteractive.expansion = 0.0;

    v.widgets.inactive.bg_fill = PANEL2;
    v.widgets.inactive.weak_bg_fill = PANEL2;
    v.widgets.inactive.bg_stroke = border;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.inactive.expansion = 0.0;

    v.widgets.hovered.bg_fill = Color32::from_rgb(0x24, 0x24, 0x24);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x24, 0x24, 0x24);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x44, 0x44, 0x44));
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, WHITE);
    v.widgets.hovered.expansion = 0.0;

    v.widgets.active.bg_fill = WHITE;
    v.widgets.active.weak_bg_fill = WHITE;
    v.widgets.active.bg_stroke = Stroke::new(1.0, WHITE);
    v.widgets.active.fg_stroke = Stroke::new(1.0, BLACK);
    v.widgets.active.expansion = 0.0;

    v.widgets.open.bg_fill = Color32::from_rgb(0x1f, 0x1f, 0x1f);
    v.widgets.open.weak_bg_fill = Color32::from_rgb(0x1f, 0x1f, 0x1f);
    v.widgets.open.bg_stroke = border;
    v.widgets.open.fg_stroke = Stroke::new(1.0, WHITE);
    v.widgets.open.expansion = 0.0;

    v.widgets.separator.bg_fill = BORDER;
    v.widgets.separator.bg_stroke = no_stroke;

    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.scroll_bar_width = 10.0;
    style.spacing.window_margin = egui::Margin::same(10);

    style
        .text_styles
        .insert(TextStyle::Heading, FontId::proportional(24.0));
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(14.0));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(14.0));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(12.0));
    style
        .text_styles
        .insert(TextStyle::Monospace, FontId::proportional(12.5));

    ctx.set_style(style);
}

/// Кубическое замедление на выходе — стандарт для UI-анимаций.
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

pub fn mono_button(text: &str, selected: bool, primary: bool) -> egui::Button<'static> {
    let is_accent = primary || selected;
    let fill = if is_accent { WHITE } else { PANEL2 };
    let stroke_color = if is_accent {
        WHITE
    } else {
        BORDER
    };
    let label_color = if is_accent { BLACK } else { TEXT };
    egui::Button::new(egui::RichText::new(text.to_string()).color(label_color))
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke_color))
}

/// Вписать `natural` в `max`, сохраняя пропорции; `max_scale` — потолок увеличения.
pub fn fit_size(natural: egui::Vec2, max: egui::Vec2, max_scale: f32) -> egui::Vec2 {
    if natural.x <= 0.0 || natural.y <= 0.0 || max.x <= 0.0 || max.y <= 0.0 {
        return max;
    }
    let s = (max.x / natural.x).min(max.y / natural.y).min(max_scale);
    egui::vec2(natural.x * s, natural.y * s)
}
