//! The screen the window opens on: the primary monitor's work area (without the taskbar), in logical points.

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};

/// Pixels per inch at 100 % scale.
const BASE_DPI: f32 = 96.0;

/// How far below a window's top edge its title bar is looked for, in logical points.
const TITLE_BAR_DEPTH: f32 = 16.0;

/// A rectangle in logical points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Area {
    /// Left edge.
    pub(crate) left: f32,
    /// Top edge.
    pub(crate) top: f32,
    /// Width.
    pub(crate) width: f32,
    /// Height.
    pub(crate) height: f32,
}

/// The primary monitor's work area (the screen without the taskbar) in logical points, if Windows gives it.
pub(crate) fn work_area() -> Option<Area> {
    let mut area: RECT = RECT::default();
    // SAFETY: `area` is a valid RECT that SPI_GETWORKAREA fills.
    unsafe {
        SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut area).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
    }
    .ok()?;
    let scale: f32 = system_scale();
    (scale > 0.0).then(|| Area {
        left: area.left as f32 / scale,
        top: area.top as f32 / scale,
        width: area.right.saturating_sub(area.left) as f32 / scale,
        height: area.bottom.saturating_sub(area.top) as f32 / scale,
    })
}

/// The scale of the system's DPI against 100 %.
fn system_scale() -> f32 {
    // SAFETY: no preconditions.
    let dpi: u32 = unsafe { GetDpiForSystem() };
    dpi as f32 / BASE_DPI
}

/// The point of a window at `left`, `top` with the width `width` (logical points) that must be on a monitor: the
/// middle of its title bar, in pixels at the scale `scale`.
fn title_bar_point(left: f32, top: f32, width: f32, scale: f32) -> (i32, i32) {
    (((left + width / 2.0) * scale).round() as i32, ((top + TITLE_BAR_DEPTH) * scale).round() as i32)
}

/// Whether the title bar of a window at `left`, `top` with the width `width` (logical points) is on a monitor.
pub(crate) fn title_bar_visible(left: f32, top: f32, width: f32) -> bool {
    let (x, y): (i32, i32) = title_bar_point(left, top, width, system_scale());
    // SAFETY: plain query; a null monitor means the point is on none.
    !unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) }.is_invalid()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The middle of the title bar, scaled to pixels.
    #[test]
    fn finds_the_title_bar() {
        assert_eq!(title_bar_point(100.0, 50.0, 800.0, 1.0), (500, 66));
        assert_eq!(title_bar_point(100.0, 50.0, 800.0, 1.5), (750, 99));
        assert_eq!(title_bar_point(-1920.0, 0.0, 960.0, 1.0), (-1440, 16));
    }
}
