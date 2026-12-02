//! The look: colors, Windows' own fonts (Bahnschrift for the state and figures, Segoe UI for the rest), spacing.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak, Margin, Stroke,
};
use eframe::epaint::text::VariationCoords;

/// Window background.
pub(crate) const BACKGROUND: Color32 = Color32::from_rgb(0x14, 0x17, 0x1C);
/// Panels and dialogs.
pub(crate) const SURFACE: Color32 = Color32::from_rgb(0x1C, 0x20, 0x28);
/// Rows, buttons, the memory bar's track.
pub(crate) const RAISED: Color32 = Color32::from_rgb(0x25, 0x2B, 0x35);
/// A hovered row or button.
pub(crate) const HOVER: Color32 = Color32::from_rgb(0x2E, 0x35, 0x41);
/// Lines between areas.
pub(crate) const LINE: Color32 = Color32::from_rgb(0x2C, 0x32, 0x3D);
/// Main text.
pub(crate) const TEXT: Color32 = Color32::from_rgb(0xE7, 0xEA, 0xF0);
/// Secondary text.
pub(crate) const MUTED: Color32 = Color32::from_rgb(0x8A, 0x92, 0xA1);
/// The memory in use that is not the listed apps'.
pub(crate) const MEMORY: Color32 = Color32::from_rgb(0x4A, 0x52, 0x60);
/// State: Auto mode waits for a game (the tray icon's blue).
pub(crate) const BLUE: Color32 = Color32::from_rgb(0x4C, 0x9A, 0xFF);
/// State: the background apps are closed (the tray icon's green).
pub(crate) const GREEN: Color32 = Color32::from_rgb(0x3F, 0xC2, 0x5A);
/// State: Manual mode (the tray icon's gray).
pub(crate) const GRAY: Color32 = Color32::from_rgb(0xA0, 0xA8, 0xB4);
/// An app closed by GameFocus.
pub(crate) const AMBER: Color32 = Color32::from_rgb(0xE8, 0xA8, 0x48);
/// Problems.
pub(crate) const RED: Color32 = Color32::from_rgb(0xF0, 0x6A, 0x6A);

/// Name of the font family of the state line and the figures.
const DISPLAY: &str = "display";
/// Name of the semibold font family of headings and names.
const STRONG: &str = "strong";

/// Weight of Bahnschrift in the state line and the figures (its `wght` axis: 300 light to 700 bold).
const DISPLAY_WEIGHT: f32 = 600.0;

/// How far Bahnschrift's glyphs move down, as a fraction of the font size, to sit on Segoe UI's line.
const DISPLAY_Y_OFFSET: f32 = 0.08;

/// Corner radius of rows and buttons, in points.
pub(crate) const RADIUS: u8 = 6;

/// The font of the state line, `size` points.
pub(crate) fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(DISPLAY.into()))
}

/// The semibold font, `size` points.
pub(crate) fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(STRONG.into()))
}

/// The body font, `size` points.
pub(crate) fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Sets the fonts, colors and spacing of `ctx`.
pub(crate) fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_visuals(visuals());
    ctx.global_style_mut(|style: &mut egui::Style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(12.0, 5.0);
        style.spacing.interact_size.y = 28.0;
        style.spacing.window_margin = Margin::same(20);
        style.text_styles.insert(egui::TextStyle::Body, body(14.5));
        style.text_styles.insert(egui::TextStyle::Button, body(14.5));
        style.text_styles.insert(egui::TextStyle::Small, body(12.0));
        style.text_styles.insert(egui::TextStyle::Heading, strong(18.0));
    });
}

/// Windows' Segoe UI and Bahnschrift ahead of egui's own fonts (which stay as the fallback for what they lack); when
/// a Windows font is missing, its family falls back to egui's.
fn fonts() -> FontDefinitions {
    let mut fonts: FontDefinitions = FontDefinitions::default();
    let folder: std::path::PathBuf = std::env::var_os("SystemRoot")
        .map_or_else(|| std::path::PathBuf::from(r"C:\Windows"), std::path::PathBuf::from)
        .join("Fonts");
    let fallback: Vec<String> = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut load = |name: &str, file: &str, tweak: FontTweak| -> Option<String> {
        let bytes: Vec<u8> = std::fs::read(folder.join(file))
            .inspect_err(|error: &std::io::Error| log::warn!("font {file} not loaded: {error}"))
            .ok()?;
        fonts.font_data.insert(name.to_owned(), Arc::new(FontData::from_owned(bytes).tweak(tweak)));
        Some(name.to_owned())
    };
    let regular: Option<String> = load("segoe", "segoeui.ttf", FontTweak::default());
    let semibold: Option<String> = load("segoe-semibold", "seguisb.ttf", FontTweak::default());
    // Bahnschrift is a variable font: its semibold weight, its glyphs set a little lower to share Segoe's line.
    let display: Option<String> = load(
        "bahnschrift",
        "bahnschrift.ttf",
        FontTweak {
            coords: VariationCoords::new([("wght", DISPLAY_WEIGHT)]),
            y_offset_factor: DISPLAY_Y_OFFSET,
            ..FontTweak::default()
        },
    );
    let family = |first: Option<String>| -> Vec<String> { first.into_iter().chain(fallback.iter().cloned()).collect() };
    fonts.families.insert(FontFamily::Proportional, family(regular.clone()));
    fonts.families.insert(FontFamily::Name(STRONG.into()), family(semibold.or(regular)));
    fonts.families.insert(FontFamily::Name(DISPLAY.into()), family(display));
    fonts
}

/// The dark look.
fn visuals() -> egui::Visuals {
    let mut visuals: egui::Visuals = egui::Visuals::dark();
    let radius: CornerRadius = CornerRadius::same(RADIUS);
    visuals.panel_fill = BACKGROUND;
    visuals.window_fill = SURFACE;
    visuals.window_stroke = Stroke::new(1.0, LINE);
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.extreme_bg_color = RAISED;
    visuals.faint_bg_color = SURFACE;
    visuals.override_text_color = Some(TEXT);
    visuals.weak_text_color = Some(MUTED);
    visuals.error_fg_color = RED;
    visuals.warn_fg_color = AMBER;
    visuals.selection.bg_fill = BLUE.gamma_multiply(0.45);
    visuals.selection.stroke = Stroke::new(1.0, BLUE);
    let widgets: &mut egui::style::Widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    for (state, fill) in [
        (&mut widgets.inactive, RAISED),
        (&mut widgets.hovered, HOVER),
        (&mut widgets.active, HOVER),
        (&mut widgets.open, HOVER),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::NONE;
        state.fg_stroke = Stroke::new(1.0, TEXT);
        state.corner_radius = radius;
        state.expansion = 0.0;
    }
    widgets.hovered.bg_stroke = Stroke::new(1.0, LINE);
    visuals
}
