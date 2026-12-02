//! Windows notifications (toasts). An unpackaged app registers its AppUserModelID under the current user's
//! `Software\Classes\AppUserModelId`, or Windows shows its toasts under another program's name.
#![allow(dead_code, reason = "wired into the app in a later step")]

use std::thread;

use tauri_winrt_notification::{Sound, Toast};

use crate::APP_NAME;

/// The app's AppUserModelID.
const APP_ID: &str = "iRingil.GameFocus";

/// Registry key of the registration.
const REGISTRATION_KEY: &str = r"Software\Classes\AppUserModelId\iRingil.GameFocus";

/// Shows notifications under the app's name.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Notifier {
    /// Whether the registration worked; without it toasts would carry another program's name, so none are shown.
    registered: bool,
}

impl Notifier {
    /// Registers the app for notifications.
    pub(crate) fn new() -> Self {
        let registration: windows_registry::Result<()> = windows_registry::CURRENT_USER
            .create(REGISTRATION_KEY)
            .and_then(|key: windows_registry::Key| key.set_string("DisplayName", APP_NAME));
        if let Err(error) = &registration {
            log::warn!("notifications are off: {error}");
        }
        Self { registered: registration.is_ok() }
    }

    /// Shows a notification with `text`, on a thread of its own (the first toast starts the notification machinery,
    /// which takes a moment).
    pub(crate) fn show(self, text: &str) {
        if !self.registered {
            return;
        }
        let text: String = text.to_owned();
        let spawned: std::io::Result<thread::JoinHandle<()>> =
            thread::Builder::new().name(String::from("notification")).spawn(move || {
                let toast: Toast = Toast::new(APP_ID).title(APP_NAME).text1(&text).sound(Some(Sound::Default));
                if let Err(error) = toast.show() {
                    log::warn!("cannot show a notification: {error}");
                }
            });
        if let Err(error) = spawned {
            log::warn!("cannot start the notification thread: {error}");
        }
    }
}
