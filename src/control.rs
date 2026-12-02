//! Closing and starting apps.
//!
//! Closing asks every top-level window of the app to close (WM_CLOSE) and terminates what is still running after a
//! grace period; starting repeats the launch read from the running process.
#![allow(dead_code, reason = "prototype: used by the live test until the app is built")]

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WAIT_TIMEOUT, WPARAM};
use windows::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess,
    WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostMessageW, WM_CLOSE,
};
use windows::core::{BOOL, Owned};

use crate::process::{ExeGroup, LaunchInfo, ProcessError};

/// How often a closing app is checked for having exited.
const EXIT_POLL: Duration = Duration::from_millis(200);

/// Exit code given to a terminated process.
const TERMINATED_EXIT_CODE: u32 = 1;

/// The top-level windows of a set of processes.
#[derive(Debug, Default)]
pub(crate) struct AppWindows {
    /// Visible windows without an owner (main windows).
    pub(crate) visible: Vec<HWND>,
    /// Hidden windows without an owner (tray apps keep one to receive messages).
    pub(crate) hidden: Vec<HWND>,
    /// How many of the visible ones are minimized.
    pub(crate) minimized: usize,
}

impl AppWindows {
    /// Finds the unowned top-level windows of the processes `pids`.
    pub(crate) fn of(pids: &[u32]) -> Self {
        let mut search: WindowSearch<'_> = WindowSearch { pids, windows: Self::default() };
        // SAFETY: the callback gets `search` back through the LPARAM only during this call, while it is alive.
        // EnumWindows fails only when the callback stops it, which this one never does.
        let _ = unsafe { EnumWindows(Some(collect_window), LPARAM((&raw mut search) as isize)) };
        search.windows
    }
}

/// State of one `EnumWindows` pass.
struct WindowSearch<'a> {
    /// The processes whose windows are wanted.
    pids: &'a [u32],
    /// The windows found so far.
    windows: AppWindows,
}

/// `EnumWindows` callback: keeps the unowned windows of the wanted processes.
///
/// # Safety
///
/// `search` must point to a live `WindowSearch`, as `AppWindows::of` passes it.
unsafe extern "system" fn collect_window(window: HWND, search: LPARAM) -> BOOL {
    // SAFETY: `AppWindows::of` passes a pointer to its `WindowSearch`, alive for the whole enumeration.
    let search: &mut WindowSearch<'_> = unsafe { &mut *(search.0 as *mut WindowSearch<'_>) };
    let mut pid: u32 = 0;
    // SAFETY: `window` comes from EnumWindows; `pid` is a valid out pointer.
    unsafe { GetWindowThreadProcessId(window, Some(&raw mut pid)) };
    // SAFETY: plain query of a window handle from EnumWindows.
    let owned: bool = unsafe { GetWindow(window, GW_OWNER) }.is_ok_and(|owner: HWND| !owner.is_invalid());
    if search.pids.contains(&pid) && !owned {
        // SAFETY: plain queries of a window handle from EnumWindows.
        let (visible, minimized): (bool, bool) =
            unsafe { (IsWindowVisible(window).as_bool(), IsIconic(window).as_bool()) };
        if visible {
            search.windows.visible.push(window);
            if minimized {
                search.windows.minimized = search.windows.minimized.saturating_add(1);
            }
        } else {
            search.windows.hidden.push(window);
        }
    }
    BOOL::from(true)
}

/// How closing an app went.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CloseOutcome {
    /// Every process exited by itself within the grace period.
    Closed,
    /// Some processes were still running after the grace period and were terminated.
    Terminated {
        /// How many processes were terminated.
        count: usize,
    },
}

/// A process of an app being closed, held open so its id cannot be reused meanwhile.
struct HeldProcess {
    /// Handle with the rights to wait for and terminate the process.
    handle: Owned<HANDLE>,
}

impl HeldProcess {
    /// Whether the process has exited.
    fn has_exited(&self) -> bool {
        // SAFETY: a zero-timeout wait on a handle owned by `self`.
        let state: windows::Win32::Foundation::WAIT_EVENT = unsafe { WaitForSingleObject(*self.handle, 0) };
        // A failed wait means the handle is unusable: nothing left to wait for.
        state != WAIT_TIMEOUT
    }
}

/// Closes the app `group`: WM_CLOSE to each of its top-level windows (visible and hidden), then waits up to `grace`
/// and terminates the processes still running.
///
/// # Errors
///
/// Fails when a process still running cannot be terminated.
pub(crate) fn close(group: &ExeGroup, grace: Duration) -> Result<CloseOutcome, ProcessError> {
    // 1. Hold the processes, so the ids stay theirs until we are done. Those already gone are skipped.
    let held: Vec<HeldProcess> = group
        .pids
        .iter()
        .filter_map(|&pid: &u32| {
            // SAFETY: plain call; the handle is owned right away.
            unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, pid) }
                .ok()
                .map(|handle: HANDLE| HeldProcess {
                    // SAFETY: the handle was just opened and is owned only here.
                    handle: unsafe { Owned::new(handle) },
                })
        })
        .collect();
    // 2. Ask every top-level window to close.
    let windows: AppWindows = AppWindows::of(&group.pids);
    for window in windows.visible.iter().chain(&windows.hidden) {
        // SAFETY: posting a message to a window handle; a window gone meanwhile only makes the call fail.
        let _ = unsafe { PostMessageW(Some(*window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    // 3. Wait for them to exit.
    let deadline: Instant = Instant::now().checked_add(grace).unwrap_or_else(Instant::now);
    while Instant::now() < deadline && !held.iter().all(HeldProcess::has_exited) {
        thread::sleep(EXIT_POLL);
    }
    // 4. Terminate the rest.
    let mut terminated: usize = 0;
    for process in held.iter().filter(|process: &&HeldProcess| !process.has_exited()) {
        // SAFETY: terminating a process through a handle owned by `process`.
        unsafe { TerminateProcess(*process.handle, TERMINATED_EXIT_CODE) }
            .map_err(|source: windows::core::Error| ProcessError::Win32 { call: "TerminateProcess", source })?;
        terminated = terminated.saturating_add(1);
    }
    Ok(if terminated == 0 { CloseOutcome::Closed } else { CloseOutcome::Terminated { count: terminated } })
}

/// Starts an app again the way `launch` describes: an MSIX app through its application id, any other with the same
/// command line and current directory.
///
/// # Errors
///
/// Fails when the launch is incomplete (no exe path) or the process cannot be started.
pub(crate) fn start(launch: &LaunchInfo) -> Result<(), StartError> {
    if let Ok(Some(app_id)) = &launch.app_user_model_id {
        Command::new("explorer.exe")
            .arg(format!("shell:AppsFolder\\{app_id}"))
            .spawn()
            .map_err(StartError::Spawn)?;
        return Ok(());
    }
    let exe: &PathBuf = launch.exe_path.as_ref().map_err(|_| StartError::NoExePath)?;
    let mut command: Command = Command::new(exe);
    if let Ok(line) = &launch.command_line {
        command.raw_arg(arguments_of(line));
    }
    if let Ok(directory) = &launch.current_dir {
        command.current_dir(directory);
    }
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // Out of our job object, if we run in one, so the app outlives GameFocus; not every job allows it.
    let spawned: std::io::Result<std::process::Child> = command.creation_flags(CREATE_BREAKAWAY_FROM_JOB.0).spawn();
    match spawned {
        Ok(_) => Ok(()),
        Err(_) => command.creation_flags(0).spawn().map(|_| ()).map_err(StartError::Spawn),
    }
}

/// A failure to start an app.
#[derive(Debug, thiserror::Error)]
pub(crate) enum StartError {
    /// The exe path of the app was never read.
    #[error("the exe path of the app is unknown")]
    NoExePath,
    /// Windows refused to start the process.
    #[error("the app could not be started: {0}")]
    Spawn(#[source] std::io::Error),
}

/// The arguments of a Windows command line: everything after the program part (quoted, or up to the first space).
fn arguments_of(line: &str) -> &str {
    let rest: &str = match line.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').map_or("", |(_, rest): (&str, &str)| rest),
        None => line.split_once(' ').map_or("", |(_, rest): (&str, &str)| rest),
    };
    rest.trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The program part is dropped, quoted or not, and the arguments are kept as written.
    #[test]
    fn splits_arguments_off_the_program() {
        assert_eq!(arguments_of("\"C:\\Program Files\\a.exe\" --control"), "--control");
        assert_eq!(arguments_of("\"C:\\Program Files\\a.exe\" "), "");
        assert_eq!(arguments_of("C:\\a.exe -x \"y z\""), "-x \"y z\"");
        assert_eq!(arguments_of("C:\\a.exe"), "");
    }

    /// Closes and restarts the user's background apps one by one and reports what happened; run by hand:
    /// `cargo test live_close_and_start -- --ignored --nocapture --test-threads=1`.
    #[test]
    #[ignore = "closes and restarts real apps of this PC"]
    fn live_close_and_start() {
        /// Grace period before termination.
        const GRACE: Duration = Duration::from_secs(5);
        /// Time given to a restarted app to show its windows.
        const SETTLE: Duration = Duration::from_secs(8);
        let targets: [&str; 7] = [
            r"C:\Program Files\HWiNFO\HWiNFO.exe",
            r"C:\Program Files\Rainmeter\Rainmeter.exe",
            r"C:\Program Files (x86)\AnyDesk\AnyDesk.exe",
            r"C:\Program Files\Nextcloud\nextcloud.exe",
            r"C:\Users\Ringil\AppData\Local\Programs\MyDL\my-dl.exe",
            r"\app\Claude.exe",
            r"C:\Users\Ringil\AppData\Roaming\Telegram Desktop\Telegram.exe",
        ];
        let matches = |group: &ExeGroup, target: &str| -> bool {
            let path: String = group.exe_path.to_string_lossy().to_lowercase();
            let target: String = target.to_lowercase();
            if target.starts_with('\\') {
                path.contains("\\windowsapps\\claude_") && path.ends_with(&target)
            } else {
                path == target
            }
        };
        for target in targets {
            println!("== {target}");
            let groups: Vec<ExeGroup> = ExeGroup::running_in_own_session().expect("process list");
            let Some(group) = groups.iter().find(|group: &&ExeGroup| matches(group, target)) else {
                println!("   not running, skipped");
                continue;
            };
            let launch: LaunchInfo = LaunchInfo::read(group.root_pid).expect("launch");
            let before: AppWindows = AppWindows::of(&group.pids);
            println!(
                "   before: {} processes, windows visible {} (minimized {}), hidden {}; command line {:?}",
                group.pids.len(),
                before.visible.len(),
                before.minimized,
                before.hidden.len(),
                launch.command_line.as_ref().map_err(ToString::to_string)
            );
            let started: Instant = Instant::now();
            let outcome: Result<CloseOutcome, ProcessError> = close(group, GRACE);
            println!("   close: {outcome:?} after {:.1} s", started.elapsed().as_secs_f32());
            thread::sleep(Duration::from_secs(1));
            println!("   start: {:?}", start(&launch).map_err(|error: StartError| error.to_string()));
            thread::sleep(SETTLE);
            let groups: Vec<ExeGroup> = ExeGroup::running_in_own_session().expect("process list");
            match groups.iter().find(|group: &&ExeGroup| matches(group, target)) {
                Some(group) => {
                    let after: AppWindows = AppWindows::of(&group.pids);
                    let elevated: Result<bool, String> = LaunchInfo::read(group.root_pid)
                        .map_err(|error: ProcessError| error.to_string())
                        .and_then(|info: LaunchInfo| info.elevated.map_err(|error: ProcessError| error.to_string()));
                    println!(
                        "   after: {} processes, windows visible {} (minimized {}), hidden {}; elevated {elevated:?}",
                        group.pids.len(),
                        after.visible.len(),
                        after.minimized,
                        after.hidden.len()
                    );
                }
                None => println!("   after: NOT RUNNING"),
            }
        }
    }
}
