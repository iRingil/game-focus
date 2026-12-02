//! The taskbar's theme (Windows' "system" theme, apart from the apps' theme), which the tray icon's colors follow.
//!
//! It is watched without polling: a thread sleeps in `RegNotifyChangeKeyValue` until Windows changes the theme key.

use std::thread;

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, KEY_QUERY_VALUE, REG_NOTIFY_CHANGE_LAST_SET, RegNotifyChangeKeyValue,
    RegOpenKeyExW,
};
use windows::core::{Owned, w};

/// The registry key of the themes, under the current user.
const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

/// The value telling the taskbar's theme: 1 light, 0 (or missing) dark.
const VALUE: &str = "SystemUsesLightTheme";

/// The theme of the taskbar, where the tray icon is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum TaskbarTheme {
    /// A dark taskbar (Windows' default).
    #[default]
    Dark,
    /// A light taskbar.
    Light,
}

impl TaskbarTheme {
    /// The taskbar's theme now (dark when it cannot be read).
    pub(crate) fn current() -> Self {
        let light: bool = windows_registry::CURRENT_USER
            .open(KEY)
            .and_then(|key: windows_registry::Key| key.get_u32(VALUE))
            .is_ok_and(|value: u32| value == 1);
        if light { Self::Light } else { Self::Dark }
    }

    /// Calls `on_change` with the new theme, on a thread of its own, each time the taskbar's theme changes.
    pub(crate) fn watch(on_change: impl Fn(Self) + Send + 'static) {
        let spawned: std::io::Result<thread::JoinHandle<()>> =
            thread::Builder::new().name(String::from("taskbar-theme")).spawn(move || watch_key(&on_change));
        if let Err(error) = spawned {
            log::warn!("cannot watch the taskbar's theme: {error}");
        }
    }
}

/// Waits for changes of the themes key forever, calling `on_change` when the taskbar's theme is another than before.
fn watch_key(on_change: &dyn Fn(TaskbarTheme)) {
    let mut opened: HKEY = HKEY::default();
    // The same path as `KEY` (`w!` needs a literal).
    // SAFETY: a NUL-terminated key path; `opened` is a valid out pointer, owned right after.
    let status: windows::Win32::Foundation::WIN32_ERROR = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            None,
            KEY_NOTIFY | KEY_QUERY_VALUE,
            &raw mut opened,
        )
    };
    if status != ERROR_SUCCESS {
        log::warn!("cannot open the themes key: {status:?}");
        return;
    }
    // SAFETY: the key was just opened and is owned only here; dropping closes it.
    let key: Owned<HKEY> = unsafe { Owned::new(opened) };
    let mut last: TaskbarTheme = TaskbarTheme::current();
    loop {
        // SAFETY: `key` is open with KEY_NOTIFY; a synchronous wait (no event) until a value of the key changes.
        let waited: windows::Win32::Foundation::WIN32_ERROR =
            unsafe { RegNotifyChangeKeyValue(*key, false, REG_NOTIFY_CHANGE_LAST_SET, None, false) };
        if waited != ERROR_SUCCESS {
            log::warn!("the taskbar theme watch stopped: {waited:?}");
            return;
        }
        let now: TaskbarTheme = TaskbarTheme::current();
        if now != last {
            last = now;
            on_change(now);
        }
    }
}
