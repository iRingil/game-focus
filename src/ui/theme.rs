//! The look: two palettes (dark and light) taken from the icon's artwork (ink navy, electric blue, neon lime), Windows'
//! own fonts (Bahnschrift for the state and figures, Segoe UI for the rest), spacing, and the neon glow of the state.
//!
//! The theme follows Windows' app theme (Auto) or is fixed to dark or light. Following Windows costs nothing: Windows
//! tells every window when its theme changes (`WM_SETTINGCHANGE`), winit turns that into a theme event and egui picks
//! the matching visuals; nothing is polled. Every text and mark color is checked by APCA (tests below).

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak, Margin, Shadow, Stroke,
};
use eframe::epaint::text::VariationCoords;

/// The colors of one theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Palette {
    /// Window background.
    pub(crate) background: Color32,
    /// The top bar, the state area and dialogs.
    pub(crate) surface: Color32,
    /// The sunken wells the lists sit in.
    pub(crate) well: Color32,
    /// Rows and buttons.
    pub(crate) raised: Color32,
    /// A hovered row or button.
    pub(crate) hover: Color32,
    /// Lines and the wells' rims.
    pub(crate) line: Color32,
    /// Main text.
    pub(crate) text: Color32,
    /// Secondary text.
    pub(crate) muted: Color32,
    /// The memory bar's track (free memory).
    pub(crate) track: Color32,
    /// The memory in use by Windows and the apps not listed.
    pub(crate) memory: Color32,
    /// Blue: Auto mode waiting, the background apps' share of memory (text and marks).
    pub(crate) blue: Color32,
    /// Fill of the blue buttons (Play).
    pub(crate) blue_fill: Color32,
    /// Text on the blue buttons.
    pub(crate) on_blue: Color32,
    /// Lime: the apps are closed, memory freed (text and marks).
    pub(crate) lime: Color32,
    /// Fill of the lime buttons (Close all) and the switch when on.
    pub(crate) lime_fill: Color32,
    /// Text on the lime buttons.
    pub(crate) on_lime: Color32,
    /// Manual mode's state.
    pub(crate) gray: Color32,
    /// An app closed by GameFocus.
    pub(crate) amber: Color32,
    /// Problems.
    pub(crate) red: Color32,
    /// How strong the glow is (the opacity of its color): neon on the dark, a soft halo on the light.
    pub(crate) glow: f32,
    /// Opacity of the shadow under dialogs.
    pub(crate) shadow: u8,
}

/// The dark palette: the artwork's ink navy with its neon.
pub(crate) const DARK: Palette = Palette {
    background: Color32::from_rgb(0x0B, 0x12, 0x20),
    surface: Color32::from_rgb(0x12, 0x1B, 0x2E),
    well: Color32::from_rgb(0x07, 0x0C, 0x17),
    raised: Color32::from_rgb(0x1A, 0x25, 0x3D),
    hover: Color32::from_rgb(0x24, 0x31, 0x4E),
    line: Color32::from_rgb(0x4A, 0x5B, 0x80),
    text: Color32::from_rgb(0xE8, 0xEE, 0xF8),
    muted: Color32::from_rgb(0x98, 0xA6, 0xC2),
    track: Color32::from_rgb(0x1A, 0x25, 0x3D),
    memory: Color32::from_rgb(0x56, 0x66, 0x86),
    blue: Color32::from_rgb(0x52, 0xAA, 0xFF),
    blue_fill: Color32::from_rgb(0x7C, 0xC0, 0xFF),
    on_blue: Color32::from_rgb(0x06, 0x0B, 0x14),
    lime: Color32::from_rgb(0x9E, 0xF0, 0x1A),
    lime_fill: Color32::from_rgb(0x9E, 0xF0, 0x1A),
    on_lime: Color32::from_rgb(0x06, 0x0B, 0x14),
    gray: Color32::from_rgb(0xA0, 0xAC, 0xC2),
    amber: Color32::from_rgb(0xFF, 0xB4, 0x4A),
    red: Color32::from_rgb(0xFF, 0x76, 0x76),
    glow: 0.55,
    shadow: 140,
};

/// The light palette: cool paper and white cards; the neon turned deep enough to read on white.
pub(crate) const LIGHT: Palette = Palette {
    background: Color32::from_rgb(0xEC, 0xF0, 0xF7),
    surface: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    well: Color32::from_rgb(0xE1, 0xE7, 0xF1),
    raised: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    hover: Color32::from_rgb(0xF2, 0xF6, 0xFD),
    line: Color32::from_rgb(0xA4, 0xB1, 0xC9),
    text: Color32::from_rgb(0x0D, 0x15, 0x26),
    muted: Color32::from_rgb(0x4A, 0x57, 0x70),
    track: Color32::from_rgb(0xE2, 0xE8, 0xF2),
    memory: Color32::from_rgb(0xB0, 0xBB, 0xD0),
    blue: Color32::from_rgb(0x0A, 0x5C, 0xCC),
    blue_fill: Color32::from_rgb(0x0A, 0x5C, 0xCC),
    on_blue: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    lime: Color32::from_rgb(0x2F, 0x7A, 0x00),
    lime_fill: Color32::from_rgb(0x8C, 0xE0, 0x1C),
    on_lime: Color32::from_rgb(0x0D, 0x15, 0x26),
    gray: Color32::from_rgb(0x55, 0x62, 0x7B),
    amber: Color32::from_rgb(0x9A, 0x55, 0x00),
    red: Color32::from_rgb(0xB8, 0x24, 0x24),
    glow: 0.35,
    shadow: 60,
};

/// Which theme the window uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ThemeChoice {
    /// The one Windows uses for apps, followed as it changes.
    #[default]
    Auto,
    /// Always dark.
    Dark,
    /// Always light.
    Light,
}

impl ThemeChoice {
    /// All choices, in the order offered.
    pub(crate) const ALL: [Self; 3] = [Self::Auto, Self::Dark, Self::Light];

    /// The name stored in the settings.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    /// The choice stored as `key`, if it is one.
    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice: &Self| choice.key() == key)
    }

    /// The choice as egui takes it.
    fn preference(self) -> egui::ThemePreference {
        match self {
            Self::Auto => egui::ThemePreference::System,
            Self::Dark => egui::ThemePreference::Dark,
            Self::Light => egui::ThemePreference::Light,
        }
    }
}

/// Name of the font family of the state line and the figures.
const DISPLAY: &str = "display";
/// Name of the semibold font family of headings and names.
const STRONG: &str = "strong";

/// Weight of Bahnschrift in the state line and the figures (its `wght` axis: 300 light to 700 bold).
const DISPLAY_WEIGHT: f32 = 600.0;

/// How far Bahnschrift's glyphs move down, as a fraction of the font size, to sit on Segoe UI's line.
const DISPLAY_Y_OFFSET: f32 = 0.22;

/// Corner radius of rows and buttons, in points.
pub(crate) const RADIUS: u8 = 7;

/// Corner radius of the wells and dialogs, in points.
pub(crate) const BIG_RADIUS: u8 = 12;

/// Padding inside buttons, in points.
pub(crate) const BUTTON_PADDING: egui::Vec2 = egui::vec2(14.0, 7.0);

/// The palette of the theme `ctx` shows now.
pub(crate) fn palette(ctx: &egui::Context) -> &'static Palette {
    match ctx.theme() {
        egui::Theme::Dark => &DARK,
        egui::Theme::Light => &LIGHT,
    }
}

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

/// A glow of `color` around a shape in `palette`: a colored shadow without offset.
pub(crate) fn glow(palette: &Palette, color: Color32, blur: u8) -> Shadow {
    Shadow { offset: [0, 0], blur, spread: 0, color: color.gamma_multiply(palette.glow) }
}

/// Sets the fonts, both themes' colors and spacing of `ctx`, and the theme `choice`.
pub(crate) fn apply(ctx: &egui::Context, choice: ThemeChoice) {
    ctx.set_fonts(fonts());
    ctx.set_visuals_of(egui::Theme::Dark, visuals(&DARK, egui::Visuals::dark()));
    ctx.set_visuals_of(egui::Theme::Light, visuals(&LIGHT, egui::Visuals::light()));
    ctx.all_styles_mut(|style: &mut egui::Style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = BUTTON_PADDING;
        style.spacing.interact_size.y = 30.0;
        style.spacing.window_margin = Margin::same(20);
        style.text_styles.insert(egui::TextStyle::Body, body(14.5));
        style.text_styles.insert(egui::TextStyle::Button, body(14.5));
        style.text_styles.insert(egui::TextStyle::Small, body(12.5));
        style.text_styles.insert(egui::TextStyle::Heading, strong(18.0));
    });
    set_choice(ctx, choice);
}

/// Switches `ctx` to the theme `choice`.
pub(crate) fn set_choice(ctx: &egui::Context, choice: ThemeChoice) {
    ctx.set_theme(choice.preference());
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

/// egui's `base` visuals in the colors of `palette`.
fn visuals(palette: &Palette, base: egui::Visuals) -> egui::Visuals {
    let mut visuals: egui::Visuals = base;
    let radius: CornerRadius = CornerRadius::same(RADIUS);
    visuals.panel_fill = palette.background;
    visuals.window_fill = palette.surface;
    visuals.window_stroke = Stroke::new(1.0, palette.line);
    visuals.window_corner_radius = CornerRadius::same(BIG_RADIUS);
    visuals.extreme_bg_color = palette.well;
    visuals.text_edit_bg_color = Some(palette.well);
    visuals.faint_bg_color = palette.surface;
    visuals.override_text_color = Some(palette.text);
    visuals.weak_text_color = Some(palette.muted);
    visuals.error_fg_color = palette.red;
    visuals.warn_fg_color = palette.amber;
    visuals.selection.bg_fill = palette.blue.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.5, palette.blue);
    let widgets: &mut egui::style::Widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, palette.line);
    widgets.noninteractive.fg_stroke = Stroke::new(1.0, palette.text);
    for (state, fill, rim) in [
        (&mut widgets.inactive, palette.raised, palette.line),
        (&mut widgets.hovered, palette.hover, palette.muted),
        (&mut widgets.active, palette.hover, palette.blue),
        (&mut widgets.open, palette.hover, palette.line),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, rim);
        state.fg_stroke = Stroke::new(1.5, palette.text);
        state.corner_radius = radius;
        state.expansion = 0.0;
    }
    visuals
}

/// APCA (the contrast method of the WCAG 3 draft, version 0.0.98G), for the tests of the colors.
#[cfg(test)]
pub(crate) mod apca {
    use eframe::egui::Color32;

    /// Luminance of a color as APCA takes it: a plain 2.4 power per channel, with very dark colors lifted a little.
    fn luminance(color: Color32) -> f64 {
        let channel = |value: u8| -> f64 { (f64::from(value) / 255.0).powf(2.4) };
        let y: f64 =
            0.212_672_9 * channel(color.r()) + 0.715_152_2 * channel(color.g()) + 0.072_175 * channel(color.b());
        if y < 0.022 { y + (0.022 - y).powf(1.414) } else { y }
    }

    /// Perceptual contrast Lc of `text` on `ground` by APCA (WCAG 3 draft, version 0.0.98G), as a magnitude: about 0
    /// for no contrast, 106 for black on white.
    pub(crate) fn contrast(text: Color32, ground: Color32) -> f64 {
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
}

#[cfg(test)]
mod tests {
    use super::apca::contrast;
    use super::*;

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
    /// APCA level of outlines and the bar's parts against each other: seen, not read.
    const OUTLINE: f64 = 15.0;

    /// Every text and mark of both palettes has enough contrast on every ground it is drawn on.
    #[test]
    fn texts_and_marks_have_enough_contrast() {
        for (name, p) in [("dark", &DARK), ("light", &LIGHT)] {
            let grounds: Vec<Color32> = vec![p.background, p.surface, p.well, p.raised, p.hover];
            let pairs: [(&str, Color32, f64, Vec<Color32>); 12] = [
                ("text", p.text, BODY, grounds.clone()),
                ("muted", p.muted, SPOT, grounds.clone()),
                ("blue", p.blue, SPOT, grounds.clone()),
                ("lime", p.lime, SPOT, grounds.clone()),
                ("gray", p.gray, SPOT, grounds.clone()),
                ("amber", p.amber, SPOT, grounds.clone()),
                ("red", p.red, SPOT, vec![p.background, p.surface]),
                ("on blue", p.on_blue, CONTENT, vec![p.blue_fill]),
                ("on lime", p.on_lime, CONTENT, vec![p.lime_fill]),
                ("bar memory", p.memory, OUTLINE, vec![p.track]),
                ("bar parts", p.blue, MARK, vec![p.track, p.memory, p.surface]),
                ("line", p.line, OUTLINE, vec![p.well, p.background]),
            ];
            for (role, color, level, grounds) in pairs {
                for ground in grounds {
                    let lc: f64 = contrast(color, ground);
                    assert!(lc >= level, "{name} {role} on {ground:?}: Lc {lc:.1}, needs {level}");
                }
            }
            assert!(contrast(p.lime, p.track) >= MARK, "{name} lime bar part");
        }
    }

    /// Theme choices read back as stored.
    #[test]
    fn theme_choices_round_trip() {
        for choice in ThemeChoice::ALL {
            assert_eq!(ThemeChoice::from_key(choice.key()), Some(choice));
        }
    }
}
