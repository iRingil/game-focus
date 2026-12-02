//! The theme of the process's native menus (the tray icon's menu): dark or light, as the window.
//!
//! Windows draws popup menus dark only when the process asks with `SetPreferredAppMode` (uxtheme ordinal 135) and
//! refreshes them with `FlushMenuThemes` (ordinal 136). Both are undocumented but stable since Windows 10 1903, and
//! widely used (Chromium, Firefox, muda's menu bars); when they are missing, menus simply stay light.

use windows::Win32::Foundation::{FARPROC, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{PCSTR, w};

/// Ordinal of `SetPreferredAppMode` in uxtheme.dll.
const SET_PREFERRED_APP_MODE: usize = 135;

/// Ordinal of `FlushMenuThemes` in uxtheme.dll.
const FLUSH_MENU_THEMES: usize = 136;

/// `SetPreferredAppMode`'s mode forcing dark menus.
const FORCE_DARK: i32 = 2;

/// `SetPreferredAppMode`'s mode forcing light menus.
const FORCE_LIGHT: i32 = 3;

/// `SetPreferredAppMode(mode) -> previous mode`.
type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;

/// `FlushMenuThemes()`.
type FlushMenuThemes = unsafe extern "system" fn();

/// Makes the process's menus dark (`dark`) or light.
pub(crate) fn set_dark(dark: bool) {
    // SAFETY: uxtheme.dll is a system DLL loaded from System32; the module stays loaded for the process's life.
    let Ok(module) = (unsafe { LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }) else {
        log::warn!("uxtheme.dll not loaded: menus keep their theme");
        return;
    };
    let (Some(set_mode), Some(flush)) =
        (by_ordinal(module, SET_PREFERRED_APP_MODE), by_ordinal(module, FLUSH_MENU_THEMES))
    else {
        log::warn!("this Windows has no menu theming: menus keep their theme");
        return;
    };
    // SAFETY: the ordinals 135 and 136 of uxtheme.dll are `SetPreferredAppMode(i32) -> i32` and `FlushMenuThemes()`
    // on every Windows that exports them (10 1903 and later); the pointers came from the loaded module.
    unsafe {
        let set_mode: SetPreferredAppMode =
            std::mem::transmute::<unsafe extern "system" fn() -> isize, SetPreferredAppMode>(set_mode);
        let flush: FlushMenuThemes =
            std::mem::transmute::<unsafe extern "system" fn() -> isize, FlushMenuThemes>(flush);
        set_mode(if dark { FORCE_DARK } else { FORCE_LIGHT });
        flush();
    }
}

/// The function `ordinal` of `module`, if it exports one.
fn by_ordinal(module: HMODULE, ordinal: usize) -> Option<unsafe extern "system" fn() -> isize> {
    // An ordinal is passed in place of the name's pointer (MAKEINTRESOURCE).
    let name: PCSTR = PCSTR(ordinal as *const u8);
    // SAFETY: `module` is a loaded module; an ordinal below 0x10000 is a valid "name" for GetProcAddress.
    let address: FARPROC = unsafe { GetProcAddress(module, name) };
    address
}
