//! Opening a file with the program Windows has for it (the log in the text editor).

use std::path::Path;

use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, w};

/// What `ShellExecuteW` returns above on success.
const SHELL_EXECUTE_OK: isize = 32;

/// Opens `path` with its program; a failure is logged.
pub(crate) fn open(path: &Path) {
    let file: HSTRING = HSTRING::from(path.as_os_str());
    // SAFETY: NUL-terminated strings that outlive the call; no owner window.
    let result: windows::Win32::Foundation::HINSTANCE =
        unsafe { ShellExecuteW(None, w!("open"), &file, None, None, SW_SHOWNORMAL) };
    if (result.0 as isize) <= SHELL_EXECUTE_OK {
        log::warn!("cannot open {} (code {})", path.display(), result.0 as isize);
    }
}
