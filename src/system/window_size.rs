//! Keeping the window at least its minimum size however it is resized.
//!
//! The minimum size given to the window (winit's answer to `WM_GETMINMAXINFO`) holds only while the user drags its
//! frame; other programs and Windows itself (`SetWindowPos`: Snap, window managers) can make it smaller, and the layout
//! does not fit there. The window is subclassed so that every size change is held to that same minimum.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    IsIconic, IsZoomed, MINMAXINFO, SET_WINDOW_POS_FLAGS, SWP_NOSIZE, WINDOWPOS, WM_GETMINMAXINFO, WM_WINDOWPOSCHANGING,
};

/// ID of the subclass among the window's subclasses.
const SUBCLASS_ID: usize = 1;

/// `SWP_STATECHANGED`: the size change comes with minimizing, maximizing or restoring (undocumented, in `WINDOWPOS`).
const SWP_STATECHANGED: SET_WINDOW_POS_FLAGS = SET_WINDOW_POS_FLAGS(0x8000);

/// Holds every size change of `window` to the minimum size the window gives for dragging. Must run on the window's
/// thread.
///
/// # Errors
///
/// Fails when Windows refuses the subclass.
pub(crate) fn keep_min_size(window: HWND) -> windows::core::Result<()> {
    // SAFETY: `window` is a live window of this thread (the caller's); the procedure fits SUBCLASSPROC and lives for the
    // whole program.
    unsafe { SetWindowSubclass(window, Some(hold_min_size), SUBCLASS_ID, 0) }.ok()
}

/// The size `(width, height)` raised to at least `min` in each direction.
fn at_least(size: (i32, i32), min: (i32, i32)) -> (i32, i32) {
    (size.0.max(min.0), size.1.max(min.1))
}

/// The subclass procedure: a size change of a window neither minimized nor maximized is raised to the minimum.
///
/// # Safety
///
/// Called by Windows with the messages of the subclassed window; `lparam` of `WM_WINDOWPOSCHANGING` points to a
/// `WINDOWPOS` Windows owns for the call.
unsafe extern "system" fn hold_min_size(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if message == WM_WINDOWPOSCHANGING && lparam.0 != 0 {
        // SAFETY: for this message `lparam` points to the WINDOWPOS of the change, writable during the call.
        let position: &mut WINDOWPOS = unsafe { &mut *(lparam.0 as *mut WINDOWPOS) };
        // SAFETY: plain queries of the window being handled.
        let (minimized, maximized): (bool, bool) = unsafe { (IsIconic(window).as_bool(), IsZoomed(window).as_bool()) };
        let resizes: bool = !position.flags.contains(SWP_NOSIZE) && !position.flags.contains(SWP_STATECHANGED);
        if resizes && !minimized && !maximized {
            let mut limits: MINMAXINFO = MINMAXINFO::default();
            // SAFETY: the window's own procedure fills the MINMAXINFO it is given, alive across the call.
            unsafe { DefSubclassProc(window, WM_GETMINMAXINFO, WPARAM(0), LPARAM((&raw mut limits) as isize)) };
            let min: (i32, i32) = (limits.ptMinTrackSize.x, limits.ptMinTrackSize.y);
            (position.cx, position.cy) = at_least((position.cx, position.cy), min);
        }
    }
    // SAFETY: passes the message on to the window's own procedure, as every subclass must.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A smaller size is raised to the minimum in each direction on its own; a bigger one is kept.
    #[test]
    fn sizes_are_raised_to_the_minimum() {
        assert_eq!(at_least((1000, 700), (1464, 840)), (1464, 840));
        assert_eq!(at_least((2000, 700), (1464, 840)), (2000, 840));
        assert_eq!(at_least((1600, 900), (1464, 840)), (1600, 900));
    }
}
