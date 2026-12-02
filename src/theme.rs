//! The look: colors taken from the icon's artwork (deep ink navy, neon lime and electric blue), Windows' own fonts
//! (Bahnschrift for the state and figures, Segoe UI for the rest), spacing, and the neon glow of the state.
//!
//! Every text and mark color is checked against its grounds by APCA (tests below).

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak, Margin, Shadow, Stroke,
};
use eframe::epaint::text::VariationCoords;

/// Window background: the ink navy of the artwork's controller.
pub(crate) const BACKGROUND: Color32 = Color32::from_rgb(0x0B, 0x12, 0x20);
/// The top bar, the state area and dialogs.
pub(crate) const SURFACE: Color32 = Color32::from_rgb(0x12, 0x1B, 0x2E);
/// The sunken wells the lists sit in.
pub(crate) const WELL: Color32 = Color32::from_rgb(0x07, 0x0C, 0x17);
/// Rows, buttons, the memory bar's track.
pub(crate) const RAISED: Color32 = Color32::from_rgb(0x1A, 0x25, 0x3D);
/// A hovered row or button.
pub(crate) const HOVER: Color32 = Color32::from_rgb(0x24, 0x31, 0x4E);
/// Lines and the wells' rims.
pub(crate) const LINE: Color32 = Color32::from_rgb(0x4A, 0x5B, 0x80);
/// Main text.
pub(crate) const TEXT: Color32 = Color32::from_rgb(0xE8, 0xEE, 0xF8);
/// Secondary text.
pub(crate) const MUTED: Color32 = Color32::from_rgb(0x98, 0xA6, 0xC2);
/// The memory in use that is not the listed apps'.
pub(crate) const MEMORY: Color32 = Color32::from_rgb(0x56, 0x66, 0x86);
/// Electric blue of the artwork's controller: Auto mode waiting, the background apps' memory.
pub(crate) const BLUE: Color32 = Color32::from_rgb(0x52, 0xAA, 0xFF);
/// Fill of the blue buttons (Play): the blue, light enough for dark text.
pub(crate) const BLUE_FILL: Color32 = Color32::from_rgb(0x7C, 0xC0, 0xFF);
/// Neon lime of the artwork's reticle: the apps are closed, memory freed, Close all.
pub(crate) const LIME: Color32 = Color32::from_rgb(0x9E, 0xF0, 0x1A);
/// Manual mode's state.
pub(crate) const GRAY: Color32 = Color32::from_rgb(0xA0, 0xAC, 0xC2);
/// An app closed by GameFocus.
pub(crate) const AMBER: Color32 = Color32::from_rgb(0xFF, 0xB4, 0x4A);
/// Problems.
pub(crate) const RED: Color32 = Color32::from_rgb(0xFF, 0x76, 0x76);
/// Text on the lime and blue buttons.
pub(crate) const ON_ACCENT: Color32 = Color32::from_rgb(0x06, 0x0B, 0x14);

/// Name of the font family of the state line and the figures.
const DISPLAY: &str = "display";
/// Name of the semibold font family of headings and names.
const STRONG: &str = "strong";

/// Weight of Bahnschrift in the state line and the figures (its `wght` axis: 300 light to 700 bold).
const DISPLAY_WEIGHT: f32 = 600.0;

/// How far Bahnschrift's glyphs move down, as a fraction of the font size, to sit on Segoe UI's line.
const DISPLAY_Y_OFFSET: f32 = 0.11;

/// Corner radius of rows and buttons, in points.
pub(crate) const RADIUS: u8 = 7;

/// Corner radius of the wells and dialogs, in points.
pub(crate) const BIG_RADIUS: u8 = 12;

/// Padding inside buttons, in points.
pub(crate) const BUTTON_PADDING: egui::Vec2 = egui::vec2(14.0, 7.0);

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

/// A neon glow of `color` around a shape: a colored shadow without offset.
pub(crate) fn glow(color: Color32, blur: u8) -> Shadow {
    Shadow { offset: [0, 0], blur, spread: 0, color: color.gamma_multiply(0.55) }
}

/// Sets the fonts, colors and spacing of `ctx`.
pub(crate) fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_visuals(visuals());
    ctx.global_style_mut(|style: &mut egui::Style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = BUTTON_PADDING;
        style.spacing.interact_size.y = 30.0;
        style.spacing.window_margin = Margin::same(20);
        style.text_styles.insert(egui::TextStyle::Body, body(14.5));
        style.text_styles.insert(egui::TextStyle::Button, body(14.5));
        style.text_styles.insert(egui::TextStyle::Small, body(12.5));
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
    visuals.window_corner_radius = CornerRadius::same(BIG_RADIUS);
    visuals.extreme_bg_color = WELL;
    visuals.text_edit_bg_color = Some(WELL);
    visuals.faint_bg_color = SURFACE;
    visuals.override_text_color = Some(TEXT);
    visuals.weak_text_color = Some(MUTED);
    visuals.error_fg_color = RED;
    visuals.warn_fg_color = AMBER;
    visuals.selection.bg_fill = BLUE.gamma_multiply(0.45);
    visuals.selection.stroke = Stroke::new(1.5, BLUE);
    let widgets: &mut egui::style::Widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    for (state, fill, rim) in [
        (&mut widgets.inactive, RAISED, LINE),
        (&mut widgets.hovered, HOVER, MUTED),
        (&mut widgets.active, HOVER, BLUE),
        (&mut widgets.open, HOVER, LINE),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, rim);
        state.fg_stroke = Stroke::new(1.5, TEXT);
        state.corner_radius = radius;
        state.expansion = 0.0;
    }
    visuals
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Luminance of a color as APCA takes it: a plain 2.4 power per channel, with very dark colors lifted a little.
    fn luminance(color: Color32) -> f64 {
        let channel = |value: u8| -> f64 { (f64::from(value) / 255.0).powf(2.4) };
        let y: f64 =
            0.212_672_9 * channel(color.r()) + 0.715_152_2 * channel(color.g()) + 0.072_175 * channel(color.b());
        if y < 0.022 { y + (0.022 - y).powf(1.414) } else { y }
    }

    /// Perceptual contrast Lc of `text` on `ground` by APCA (WCAG 3 draft, version 0.0.98G), as a magnitude: about 0
    /// for no contrast, 106 for black on white.
    fn contrast(text: Color32, ground: Color32) -> f64 {
        let (text, ground): (f64, f64) = (luminance(text), luminance(ground));
        if (ground - text).abs() < 0.000_5 {
            return 0.0;
        }
        let lightness: f64 = if ground > text {
            (ground.powf(0.56) - text.powf(0.57)) * 1.14
        } else {
            (ground.powf(0.65) - text.powf(0.62)) * 1.14
        };
        if lightness.abs() < 0.1 { 0.0 } else { (lightness.abs() - 0.027) * 100.0 }
    }

    /// The measure matches the values of the APCA reference implementation.
    #[test]
    fn the_contrast_measure_matches_the_reference_values() {
        let near = |lc: f64, expected: f64| -> bool { (lc - expected).abs() < 0.2 };
        assert!(near(contrast(Color32::BLACK, Color32::WHITE), 106.0));
        assert!(near(contrast(Color32::WHITE, Color32::BLACK), 107.9));
        assert!(near(contrast(Color32::from_rgb(0x88, 0x88, 0x88), Color32::WHITE), 63.1));
        assert!(near(contrast(Color32::WHITE, Color32::from_rgb(0x88, 0x88, 0x88)), 68.5));
    }

    /// APCA level of text read at length: names, the state line, settings.
    const BODY: f64 = 75.0;
    /// APCA level of button labels on the colored buttons.
    const CONTENT: f64 = 60.0;
    /// APCA level of short texts told apart by color too: muted hints, figures, chips.
    const SPOT: f64 = 45.0;
    /// APCA level of marks: the memory bar's parts, icons.
    const MARK: f64 = 30.0;
    /// APCA level of outlines: seen, not read.
    const OUTLINE: f64 = 15.0;

    /// Every text and mark has enough contrast on every ground it is drawn on.
    #[test]
    fn texts_and_marks_have_enough_contrast() {
        let grounds: Vec<Color32> = vec![BACKGROUND, SURFACE, WELL, RAISED, HOVER];
        let pairs: [(&str, Color32, f64, Vec<Color32>); 11] = [
            ("text", TEXT, BODY, grounds.clone()),
            ("muted", MUTED, SPOT, grounds.clone()),
            ("blue", BLUE, SPOT, grounds.clone()),
            ("lime", LIME, SPOT, grounds.clone()),
            ("gray", GRAY, SPOT, grounds.clone()),
            ("amber", AMBER, SPOT, grounds.clone()),
            ("red", RED, SPOT, vec![BACKGROUND, SURFACE]),
            ("on accent", ON_ACCENT, CONTENT, vec![LIME, BLUE_FILL]),
            ("bar memory", MEMORY, OUTLINE, vec![RAISED]),
            ("bar parts", BLUE, MARK, vec![RAISED, MEMORY]),
            ("line", LINE, OUTLINE, vec![WELL, BACKGROUND]),
        ];
        for (role, color, level, grounds) in pairs {
            for ground in grounds {
                let lc: f64 = contrast(color, ground);
                assert!(lc >= level, "{role} on {ground:?}: Lc {lc:.1}, needs {level}");
            }
        }
        assert!(contrast(LIME, RAISED) >= MARK, "lime bar part");
    }
}
