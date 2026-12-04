//! Visual language.
//!
//! A vault should feel like a place, not a dashboard: dark slate, one warm accent,
//! rounded cards, and no chrome-heavy toolbars.

use egui::{Color32, CornerRadius, FontId, Stroke, Visuals};

/// The accent — the warm light in the cairn.
pub const AMBER: Color32 = Color32::from_rgb(0xE8, 0xA8, 0x4C);
pub const AMBER_DIM: Color32 = Color32::from_rgb(0x8A, 0x66, 0x33);
pub const SLATE: Color32 = Color32::from_rgb(0x14, 0x16, 0x1A);
pub const SLATE_LIGHT: Color32 = Color32::from_rgb(0x1D, 0x20, 0x26);
pub const SLATE_CARD: Color32 = Color32::from_rgb(0x22, 0x26, 0x2D);
pub const TEXT: Color32 = Color32::from_rgb(0xE6, 0xE8, 0xEC);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x9A, 0xA1, 0xAD);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x66, 0x6D, 0x79);
pub const DANGER: Color32 = Color32::from_rgb(0xD9, 0x5C, 0x5C);
pub const GOOD: Color32 = Color32::from_rgb(0x6F, 0xC2, 0x8B);

/// Kind colours for atoms, so the list can be scanned at a glance.
pub fn kind_colour(kind: &str) -> Color32 {
    match kind {
        "preference" => Color32::from_rgb(0x7A, 0xA8, 0xE0),
        "relationship" => Color32::from_rgb(0xD8, 0x9A, 0xD0),
        "goal" => Color32::from_rgb(0x8B, 0xD1, 0x9E),
        "belief" => Color32::from_rgb(0xE0, 0xB4, 0x6B),
        "skill" => Color32::from_rgb(0xB0, 0xC4, 0x77),
        _ => TEXT_DIM,
    }
}

/// Sensitivity colours.
pub fn sensitivity_colour(sensitivity: &str) -> Color32 {
    match sensitivity {
        "medical" => Color32::from_rgb(0xE0, 0x7C, 0x7C),
        "financial" => Color32::from_rgb(0x7A, 0xA8, 0xE0),
        "legal" => Color32::from_rgb(0xC9, 0xA2, 0x6B),
        "private" => AMBER,
        _ => TEXT_FAINT,
    }
}

/// Applies the Cairn look to an egui context.
pub fn apply(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.override_text_color = Some(TEXT);
    visuals.panel_fill = SLATE;
    visuals.window_fill = SLATE_LIGHT;
    visuals.extreme_bg_color = Color32::from_rgb(0x0D, 0x0F, 0x12);
    visuals.faint_bg_color = SLATE_LIGHT;
    visuals.code_bg_color = SLATE_CARD;
    visuals.hyperlink_color = AMBER;
    visuals.selection.bg_fill = AMBER_DIM;
    visuals.selection.stroke = Stroke::new(1.0, AMBER);
    visuals.widgets.noninteractive.bg_fill = SLATE_CARD;
    visuals.widgets.noninteractive.weak_bg_fill = SLATE_CARD;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x2C, 0x31, 0x3A));
    visuals.widgets.inactive.bg_fill = SLATE_CARD;
    visuals.widgets.inactive.weak_bg_fill = SLATE_CARD;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x3A, 0x40, 0x4B));
    visuals.widgets.hovered.bg_fill = SLATE_CARD;
    visuals.widgets.hovered.weak_bg_fill = SLATE_CARD;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, AMBER_DIM);
    visuals.widgets.active.bg_fill = SLATE_LIGHT;
    visuals.widgets.active.weak_bg_fill = SLATE_LIGHT;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, AMBER);
    visuals.widgets.open.bg_fill = SLATE_LIGHT;
    visuals.widgets.open.weak_bg_fill = SLATE_LIGHT;
    visuals.error_fg_color = DANGER;
    visuals.warn_fg_color = AMBER;

    ctx.set_visuals(visuals);

    ctx.style_mut(|style| {
        style.text_styles.insert(
            egui::TextStyle::Heading,
            FontId::proportional(22.0),
        );
        style.text_styles.insert(
            egui::TextStyle::Body,
            FontId::proportional(14.5),
        );
        style.text_styles.insert(
            egui::TextStyle::Button,
            FontId::proportional(14.0),
        );
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 7.0);
        style.spacing.window_margin = egui::Margin::same(16);
        style.spacing.menu_margin = egui::Margin::same(10);
        style.spacing.scroll.bar_width = 8.0;
        style.visuals.window_corner_radius = CornerRadius::same(12);
        style.visuals.menu_corner_radius = CornerRadius::same(8);
    });
}

/// A card frame — the basic unit of the layout.
pub fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(SLATE_CARD)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(16, 14))
        .stroke(Stroke::new(1.0, Color32::from_rgb(0x2C, 0x31, 0x3A)))
}

/// A quieter frame, for nested content.
pub fn inner_card() -> egui::Frame {
    egui::Frame::new()
        .fill(Color32::from_rgb(0x1A, 0x1D, 0x23))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .stroke(Stroke::new(1.0, Color32::from_rgb(0x26, 0x2A, 0x32)))
}

/// The title treatment used at the top of a screen.
pub fn title(text: &str) -> egui::RichText {
    egui::RichText::new(text)
        .size(21.0)
        .color(TEXT)
        .strong()
}

/// A subtitle under a title.
pub fn subtitle(text: &str) -> egui::RichText {
    egui::RichText::new(text).size(13.0).color(TEXT_DIM)
}

/// Small label text.
pub fn label(text: &str) -> egui::RichText {
    egui::RichText::new(text).size(11.5).color(TEXT_FAINT)
}

/// Accent-coloured emphasis.
pub fn accent(text: &str) -> egui::RichText {
    egui::RichText::new(text).color(AMBER)
}
