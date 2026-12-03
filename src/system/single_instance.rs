//! One GameFocus per Windows session: the first instance owns a named event; a second one (started from the Start menu
//! while the first hides in the tray) signals it, so the first shows its window, and exits. Two instances would close
//! and start the same apps twice.
//!
//! The first instance also holds a named mutex while it runs and waits on a second event that asks it to quit: the
//! installer and the uninstaller (`infrastructure/inno/GameFocus.iss`) signal it and wait for the mutex to go, as
//! Windows' Restart Manager can't close a window that hides to the tray. GameFocus and its installer both run as
//! administrator, so the objects keep Windows' default security.

use std::thread;

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_EVENT, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::{Owned, PCWSTR, w};

/// Names of the objects; `Local\` keeps them to the user's session. The installer script uses `quit` and `running`.
const NAMES: Names = Names {
    show: w!("Local\\iRingil.GameFocus.Show"),
    quit: w!("Local\\iRingil.GameFocus.Quit"),
    running: w!("Local\\iRingil.GameFocus.Running"),
};

/// Names of the named objects (the tests use their own, so a running GameFocus doesn't disturb them).
#[derive(Debug, Clone, Copy)]
struct Names {
    /// Event another instance signals to have the window shown.
    show: PCWSTR,
    /// Event the installer signals to have GameFocus quit.
    quit: PCWSTR,
    /// Mutex held while the first instance runs.
    running: PCWSTR,
}

/// What the start of this process found.
#[derive(Debug)]
pub(crate) enum Claim {
    /// This is the first instance; it keeps the objects.
    First(FirstInstance),
    /// Another instance runs and was asked to show its window; this one should exit.
    Other,
}

/// The named objects of the first instance.
#[derive(Debug)]
pub(crate) struct FirstInstance {
    /// The event other instances signal.
    show: Owned<HANDLE>,
    /// The event asking to quit; `None` if it couldn't be created.
    quit: Option<Owned<HANDLE>>,
    /// The mutex telling the installer that GameFocus runs; `None` if it couldn't be created.
    running: Option<Owned<HANDLE>>,
}

// SAFETY: the handles name kernel objects, usable from any thread; they are owned by this value alone.
unsafe impl Send for FirstInstance {}

impl Claim {
    /// Creates the named objects, or asks the instance that has them to show itself.
    ///
    /// # Errors
    ///
    /// Fails when the show event cannot be created.
    pub(crate) fn take() -> windows::core::Result<Self> {
        claim_named(NAMES)
    }
}

/// [`Claim::take`] with the objects called `names`.
///
/// # Errors
///
/// Fails when the show event cannot be created.
fn claim_named(names: Names) -> windows::core::Result<Claim> {
    // SAFETY: an auto-reset event, not signaled, with a NUL-terminated name; owned right away.
    let show: Owned<HANDLE> = unsafe { Owned::new(CreateEventW(None, false, false, names.show)?) };
    // SAFETY: no preconditions; reads the error of the call just made on this thread.
    if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
        // SAFETY: as for the event above.
        let quit: Option<Owned<HANDLE>> = unsafe { CreateEventW(None, false, false, names.quit) }
            .inspect_err(|error: &windows::core::Error| log::warn!("cannot create the quit event: {error}"))
            .ok()
            // SAFETY: the handle was just created and is owned only here.
            .map(|handle: HANDLE| unsafe { Owned::new(handle) });
        // SAFETY: a mutex owned by no thread (only its existence matters), with a NUL-terminated name.
        let running: Option<Owned<HANDLE>> = unsafe { CreateMutexW(None, false, names.running) }
            .inspect_err(|error: &windows::core::Error| log::warn!("cannot create the running mark: {error}"))
            .ok()
            // SAFETY: the handle was just created and is owned only here.
            .map(|handle: HANDLE| unsafe { Owned::new(handle) });
        return Ok(Claim::First(FirstInstance { show, quit, running }));
    }
    // The first instance may bring its window to the front although this process is the one the user started.
    // SAFETY: no preconditions; failure only means Windows keeps its focus rules.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    // SAFETY: `show` is the open event.
    unsafe { SetEvent(*show) }?;
    Ok(Claim::Other)
}

impl FirstInstance {
    /// Calls `show` on a thread of its own each time another instance starts, and `quit` each time the installer
    /// asks GameFocus to quit. The thread keeps the named objects until the process ends: the running mark must
    /// outlast the window, as the program file stays in use until then.
    pub(crate) fn watch(self, show: impl Fn() + Send + 'static, quit: impl Fn() + Send + 'static) {
        let spawned: std::io::Result<thread::JoinHandle<()>> =
            thread::Builder::new().name(String::from("single-instance")).spawn(move || self.wait(&show, &quit));
        if let Err(error) = spawned {
            log::warn!("cannot watch for other instances: {error}");
        }
    }

    /// Waits for the events forever, calling `show` or `quit` for the one signaled.
    fn wait(self, show: &dyn Fn(), quit: &dyn Fn()) {
        // Held, not used: the mark exists while this thread does.
        let _running: Option<Owned<HANDLE>> = self.running;
        let mut handles: Vec<HANDLE> = vec![*self.show];
        handles.extend(self.quit.as_ref().map(|quit: &Owned<HANDLE>| **quit));
        loop {
            // SAFETY: the handles stay open while `self.show` and `self.quit` live, which is as long as this loop;
            // any one of them wakes the wait.
            let waited: WAIT_EVENT = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
            match waited.0.checked_sub(WAIT_OBJECT_0.0) {
                Some(0) => show(),
                Some(1) => quit(),
                _ => {
                    log::warn!("the single-instance wait failed ({})", waited.0);
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use windows::Win32::System::Threading::{EVENT_MODIFY_STATE, OpenEventW};

    use super::*;

    /// Names of the test objects.
    const TEST_NAMES: Names = Names {
        show: w!("Local\\iRingil.GameFocus.TestShow"),
        quit: w!("Local\\iRingil.GameFocus.TestQuit"),
        running: w!("Local\\iRingil.GameFocus.TestRunning"),
    };

    /// A second start finds the first and has its window shown; the installer can ask the first to quit.
    #[test]
    fn a_second_claim_finds_the_first_and_the_installer_can_ask_it_to_quit() {
        let Ok(Claim::First(first)) = claim_named(TEST_NAMES) else { panic!("not the first") };
        assert!(first.quit.is_some() && first.running.is_some());
        let (show_sender, shown): (mpsc::Sender<()>, mpsc::Receiver<()>) = mpsc::channel();
        let (quit_sender, quit_asked): (mpsc::Sender<()>, mpsc::Receiver<()>) = mpsc::channel();
        first.watch(
            move || {
                let _ = show_sender.send(());
            },
            move || {
                let _ = quit_sender.send(());
            },
        );
        assert!(matches!(claim_named(TEST_NAMES), Ok(Claim::Other)));
        assert!(shown.recv_timeout(Duration::from_secs(5)).is_ok(), "the window is asked for");
        // What the installer does: open the quit event with the right to signal it, and signal it.
        // SAFETY: only the right to signal is asked for; the handle is owned right away.
        let quit: Owned<HANDLE> =
            unsafe { Owned::new(OpenEventW(EVENT_MODIFY_STATE, false, TEST_NAMES.quit).expect("the quit event")) };
        // SAFETY: `quit` is the open event.
        unsafe { SetEvent(*quit) }.expect("signaled");
        assert!(quit_asked.recv_timeout(Duration::from_secs(5)).is_ok(), "asked to quit");
    }
}
