//! One GameFocus per Windows session: the first instance owns a named event; a second one (started from the Start menu
//! while the first hides in the tray) signals it, so the first shows its window, and exits. Two instances would close
//! and start the same apps twice.

use std::thread;

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_EVENT, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::{Owned, PCWSTR, w};

/// Name of the event; `Local\` keeps it to the user's session.
const SHOW_EVENT: PCWSTR = w!("Local\\iRingil.GameFocus.Show");

/// What the start of this process found.
#[derive(Debug)]
pub(crate) enum Claim {
    /// This is the first instance; it keeps the event.
    First(FirstInstance),
    /// Another instance runs and was asked to show its window; this one should exit.
    Other,
}

/// The event of the first instance.
#[derive(Debug)]
pub(crate) struct FirstInstance {
    /// The event other instances signal.
    event: Owned<HANDLE>,
}

// SAFETY: the handle names a kernel event, usable from any thread; it is owned by this value alone.
unsafe impl Send for FirstInstance {}

impl Claim {
    /// Creates the event, or asks the instance that has it to show itself.
    ///
    /// # Errors
    ///
    /// Fails when the event cannot be created.
    pub(crate) fn take() -> windows::core::Result<Self> {
        // SAFETY: an auto-reset event, not signaled, with a NUL-terminated name; owned right away.
        let event: Owned<HANDLE> = unsafe { Owned::new(CreateEventW(None, false, false, SHOW_EVENT)?) };
        // SAFETY: no preconditions; reads the error of the call just made on this thread.
        if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
            return Ok(Self::First(FirstInstance { event }));
        }
        // The first instance may bring its window to the front although this process is the one the user started.
        // SAFETY: no preconditions; failure only means Windows keeps its focus rules.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        // SAFETY: `event` is the open event.
        unsafe { SetEvent(*event) }?;
        Ok(Self::Other)
    }
}

impl FirstInstance {
    /// Calls `show` on a thread of its own each time another instance starts.
    pub(crate) fn watch(self, show: impl Fn() + Send + 'static) {
        let spawned: std::io::Result<thread::JoinHandle<()>> =
            thread::Builder::new().name(String::from("single-instance")).spawn(move || self.wait(&show));
        if let Err(error) = spawned {
            log::warn!("cannot watch for other instances: {error}");
        }
    }

    /// Waits for the event forever, calling `show` each time it is signaled.
    fn wait(self, show: &dyn Fn()) {
        loop {
            // SAFETY: waiting on the event owned by `self`, alive for the whole loop.
            let waited: WAIT_EVENT = unsafe { WaitForSingleObject(*self.event, INFINITE) };
            if waited != WAIT_OBJECT_0 {
                log::warn!("the single-instance wait failed");
                return;
            }
            show();
        }
    }
}
