//! The screen the window opens on: the primary monitor's work area (without the taskbar), in logical points.

use windows::Win32::Foundation::RECT;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};

/// Pixels per inch at 100 % scale.
const BASE_DPI: f32 = 96.0;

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
    // SAFETY: no preconditions.
    let scale: f32 = unsafe { GetDpiForSystem() } as f32 / BASE_DPI;
    (scale > 0.0).then(|| Area {
        left: area.left as f32 / scale,
        top: area.top as f32 / scale,
        width: area.right.saturating_sub(area.left) as f32 / scale,
        height: area.bottom.saturating_sub(area.top) as f32 / scale,
    })
}
