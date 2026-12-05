//! Painted glyphs and the widgets built from them: buttons with a glyph and a label, the info mark with its tooltip,
//! the on/off switch. Glyphs are drawn with shapes.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
    pos2, vec2,
};

use crate::ui::theme;

/// Size of a glyph, in points.
const GLYPH: f32 = 14.0;

/// Gap between a button's glyph and its label, in points.
const GAP: f32 = 8.0;

/// What a glyph shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Glyph {
    /// A plus: add.
    Plus,
    /// A folder: browse for a file.
    Folder,
    /// A cogwheel: settings.
    Gear,
    /// A square: stop, close the apps.
    Stop,
    /// A triangle pointing right: start, play.
    Play,
    /// A diagonal cross: remove, close a dialog.
    Cross,
    /// An `i` in a circle: more about a setting.
    Info,
    /// A pencil: rename.
    Pencil,
}

/// The look of a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    /// An ordinary button: raised, with a rim.
    Normal,
    /// A main action (Close all, Play, Add): blue.
    Blue,
}

/// Paints `glyph` centered on `center` in `color`.
pub(crate) fn paint(painter: &egui::Painter, center: Pos2, glyph: Glyph, color: Color32) {
    let c: Pos2 = center;
    let line: Stroke = Stroke::new(1.8, color);
    match glyph {
        Glyph::Plus => {
            painter.line_segment([pos2(c.x - 5.5, c.y), pos2(c.x + 5.5, c.y)], Stroke::new(2.0, color));
            painter.line_segment([pos2(c.x, c.y - 5.5), pos2(c.x, c.y + 5.5)], Stroke::new(2.0, color));
        }
        Glyph::Folder => {
            // A tab on the upper left, then the folder's body.
            let tab: Rect = Rect::from_min_max(pos2(c.x - 6.5, c.y - 5.5), pos2(c.x - 1.0, c.y - 2.0));
            painter.rect_filled(tab, CornerRadius::same(1), color);
            let body: Rect = Rect::from_min_max(pos2(c.x - 6.5, c.y - 3.5), pos2(c.x + 6.5, c.y + 5.0));
            painter.rect_stroke(body, CornerRadius::same(2), line, StrokeKind::Inside);
        }
        Glyph::Gear => {
            let tooth: Stroke = Stroke::new(2.6, color);
            for step in 0..8_u8 {
                let angle: f32 = f32::from(step) * std::f32::consts::FRAC_PI_4;
                let (dx, dy): (f32, f32) = (angle.cos(), angle.sin());
                let at = |radius: f32| -> Pos2 { pos2(c.x + dx * radius, c.y + dy * radius) };
                painter.line_segment([at(3.8), at(7.0)], tooth);
            }
            painter.circle_stroke(c, 4.2, Stroke::new(2.3, color));
        }
        Glyph::Stop => {
            painter.rect_filled(Rect::from_center_size(c, Vec2::splat(9.5)), CornerRadius::same(2), color);
        }
        Glyph::Play => {
            let points: Vec<Pos2> = vec![pos2(c.x - 4.0, c.y - 5.5), pos2(c.x + 5.5, c.y), pos2(c.x - 4.0, c.y + 5.5)];
            painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
        }
        Glyph::Cross => {
            painter.line_segment([pos2(c.x - 4.0, c.y - 4.0), pos2(c.x + 4.0, c.y + 4.0)], line);
            painter.line_segment([pos2(c.x - 4.0, c.y + 4.0), pos2(c.x + 4.0, c.y - 4.0)], line);
        }
        Glyph::Pencil => {
            // The body from the tip (bottom left) to the end (top right), the tip as a small wedge.
            painter.line_segment([pos2(c.x - 2.5, c.y + 2.5), pos2(c.x + 4.0, c.y - 4.0)], Stroke::new(2.6, color));
            let tip: Vec<Pos2> =
                vec![pos2(c.x - 5.5, c.y + 5.5), pos2(c.x - 4.2, c.y + 1.6), pos2(c.x - 1.6, c.y + 4.2)];
            painter.add(egui::Shape::convex_polygon(tip, color, Stroke::NONE));
        }
        Glyph::Info => {
            painter.circle_stroke(c, 7.0, Stroke::new(1.4, color));
            painter.circle_filled(pos2(c.x, c.y - 3.3), 1.2, color);
            painter.line_segment([pos2(c.x, c.y - 1.0), pos2(c.x, c.y + 4.0)], Stroke::new(1.8, color));
        }
    }
}

/// The keyboard focus ring around `rect` (a control drawn by hand), with corners of `radius`.
pub(crate) fn focus_ring(ui: &Ui, rect: Rect, radius: u8) {
    ui.painter().rect_stroke(
        rect.expand(2.0),
        CornerRadius::same(radius.saturating_add(2)),
        Stroke::new(1.5, theme::palette(ui.ctx()).blue),
        StrokeKind::Outside,
    );
}

/// A button showing `glyph` and `label` in `tone`.
pub(crate) fn button(ui: &mut Ui, glyph: Glyph, label: &str, tone: Tone) -> Response {
    let palette: &theme::Palette = theme::palette(ui.ctx());
    let (fill, ink, rim): (Color32, Color32, Stroke) = match tone {
        Tone::Normal => (palette.raised, palette.text, Stroke::new(1.0, palette.line)),
        Tone::Blue => (palette.blue_fill, palette.on_blue, Stroke::NONE),
    };
    let font: egui::FontId = if tone == Tone::Normal { theme::body(14.5) } else { theme::strong(14.5) };
    let text: std::sync::Arc<egui::Galley> = ui.painter().layout_no_wrap(label.to_owned(), font, ink);
    let padding: Vec2 = theme::BUTTON_PADDING;
    let size: Vec2 = vec2(
        padding.x * 2.0 + GLYPH + GAP + text.size().x,
        (text.size().y + padding.y * 2.0).max(ui.spacing().interact_size.y),
    );
    let (rect, response): (Rect, Response) = ui.allocate_exact_size(size, Sense::click());
    let enabled: bool = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    if ui.is_rect_visible(rect) {
        // Hovered: lighter; pressed: darker; disabled: faded.
        let mut fill: Color32 = if response.is_pointer_button_down_on() {
            fill.gamma_multiply(0.85)
        } else if response.hovered() {
            if tone == Tone::Normal { theme::palette(ui.ctx()).hover } else { fill.lerp_to_gamma(Color32::WHITE, 0.18) }
        } else {
            fill
        };
        let mut ink: Color32 = ink;
        if !enabled {
            fill = fill.gamma_multiply(0.45);
            ink = ink.gamma_multiply(0.5);
        }
        let painter: &egui::Painter = ui.painter();
        painter.rect(rect, CornerRadius::same(theme::RADIUS), fill, rim, StrokeKind::Inside);
        let glyph_center: Pos2 = pos2(rect.min.x + padding.x + GLYPH / 2.0, rect.center().y);
        paint(painter, glyph_center, glyph, ink);
        let text_pos: Pos2 = pos2(glyph_center.x + GLYPH / 2.0 + GAP, rect.center().y - text.size().y / 2.0);
        painter.galley_with_override_text_color(text_pos, text, ink);
        if response.has_focus() {
            focus_ring(ui, rect, theme::RADIUS);
        }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A dot in the top right corner of the control in `rect`.
pub(crate) fn mark(ui: &Ui, rect: Rect) {
    let palette: &theme::Palette = theme::palette(ui.ctx());
    let center: Pos2 = pos2(rect.right() - 3.0, rect.top() + 3.0);
    ui.painter().circle_filled(center, 5.0, palette.background);
    ui.painter().circle_filled(center, 3.5, palette.blue);
}

/// The info mark: an `i` in a circle; hovering it, or reaching it with Tab, shows `text`.
pub(crate) fn info(ui: &mut Ui, text: &str) -> Response {
    let (rect, response): (Rect, Response) =
        ui.allocate_exact_size(Vec2::splat(18.0), Sense::focusable_noninteractive());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    let focused: bool = response.has_focus();
    let color: Color32 =
        if response.hovered() || focused { theme::palette(ui.ctx()).text } else { theme::palette(ui.ctx()).muted };
    paint(ui.painter(), rect.center(), Glyph::Info, color);
    if focused {
        focus_ring(ui, rect, 9);
        response.show_tooltip_text(text);
        response
    } else {
        response.on_hover_text(text)
    }
}

/// An on/off switch bound to `on`, named `label` for screen readers; returns its response (changed when flipped).
pub(crate) fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let size: Vec2 = vec2(40.0, 22.0);
    let (rect, mut response): (Rect, Response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let enabled: bool = ui.is_enabled();
    let state: bool = *on;
    response.widget_info(|| WidgetInfo::selected(Role::Switch, enabled, state, label));
    let position: f32 = ui.ctx().animate_bool_responsive(response.id, *on);
    let palette: &theme::Palette = theme::palette(ui.ctx());
    let track: Color32 = if *on { palette.blue_fill } else { palette.raised };
    let rim: Stroke = if *on { Stroke::NONE } else { Stroke::new(1.0, palette.line) };
    let painter: &egui::Painter = ui.painter();
    painter.rect(rect, CornerRadius::same(11), track, rim, StrokeKind::Inside);
    let knob_x: f32 = egui::lerp((rect.left() + 11.0)..=(rect.right() - 11.0), position);
    let knob: Color32 = if *on { palette.on_blue } else { palette.muted };
    painter.circle_filled(pos2(knob_x, rect.center().y), 7.5, knob);
    if response.has_focus() {
        focus_ring(ui, rect, 11);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A segmented switch over `options` (each a value and its label) bound to `value`: the chosen segment stands up from
/// a well as a raised plate. Each segment is at least `min_width` wide; returns the segments' responses in order.
pub(crate) fn segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    value: &mut T,
    options: &[(T, &str)],
    min_width: f32,
) -> Vec<Response> {
    let palette: &theme::Palette = theme::palette(ui.ctx());
    let (well, line, raised, text, muted): (Color32, Color32, Color32, Color32, Color32) =
        (palette.well, palette.line, palette.raised, palette.text, palette.muted);
    let mut responses: Vec<Response> = Vec::with_capacity(options.len());
    egui::Frame::new()
        .fill(well)
        .stroke(Stroke::new(1.0, line))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(egui::Margin::same(3))
        .show(ui, |ui: &mut Ui| {
            // The segments stand in a row wherever the switch is placed (a dialog lays its content out in a column).
            ui.horizontal(|ui: &mut Ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for &(option, label) in options {
                    let selected: bool = *value == option;
                    let caption: egui::RichText = if selected {
                        egui::RichText::new(label).font(theme::strong(14.5)).color(text)
                    } else {
                        egui::RichText::new(label).color(muted)
                    };
                    let (fill, rim): (Color32, Stroke) =
                        if selected { (raised, Stroke::new(1.0, line)) } else { (Color32::TRANSPARENT, Stroke::NONE) };
                    let button: egui::Button<'_> = egui::Button::new(caption)
                        .fill(fill)
                        .stroke(rim)
                        .corner_radius(CornerRadius::same(theme::RADIUS))
                        .min_size(Vec2::new(min_width, 28.0))
                        .selected(selected);
                    let response: Response = ui.add(button);
                    if response.clicked() {
                        *value = option;
                    }
                    responses.push(response);
                }
            });
        });
    responses
}

/// Paints `text` centered in `rect` (used for the initials of apps without an icon).
pub(crate) fn centered_text(painter: &egui::Painter, rect: Rect, text: String, font: egui::FontId, color: Color32) {
    painter.text(rect.center(), Align2::CENTER_CENTER, text, font, color);
}
