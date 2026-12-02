//! Closing and starting apps.
//!
//! Closing asks every top-level window of the app to close (WM_CLOSE) and terminates what is still running after a
//! grace period; starting uses the app's autostart switches, or the launch read from the running process.
#![allow(dead_code, reason = "prototype: used by the live test until the app is built")]

use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WAIT_TIMEOUT, WPARAM};
use windows::Win32::System::Threading::{
    CreateProcessW, OpenProcess, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    STARTUPINFOW, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostMessageW, WM_CLOSE,
};
use windows::core::{BOOL, HSTRING, Owned, PCWSTR, PWSTR};

use crate::autostart::{AutostartEntry, split_command_line};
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

/// Where the arguments of a launch come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LaunchOrigin {
    /// An MSIX app, started through its application id.
    Package,
    /// The app's autostart entry (its switches start it quietly).
    Autostart,
    /// The command line of the running process.
    Running,
}

/// How to start an app again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Launch {
    /// The program to run.
    pub(crate) program: PathBuf,
    /// Its arguments, as one command-line string.
    pub(crate) arguments: String,
    /// Its working directory, if known.
    pub(crate) directory: Option<PathBuf>,
    /// Where the arguments come from.
    pub(crate) origin: LaunchOrigin,
}

impl Launch {
    /// Chooses how to start the app read as `info`: an MSIX app through its id; otherwise the arguments of its
    /// autostart entry when it has one in `autostart`, else those of its running command line (none when neither has
    /// any).
    ///
    /// # Errors
    ///
    /// Fails when the exe path of a non-MSIX app was not read.
    pub(crate) fn choose(info: &LaunchInfo, autostart: &[AutostartEntry]) -> Result<Self, StartError> {
        if let Ok(Some(app_id)) = &info.app_user_model_id {
            let windows: PathBuf =
                std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
            return Ok(Self {
                program: windows.join("explorer.exe"),
                arguments: format!(r"shell:AppsFolder\{app_id}"),
                directory: None,
                origin: LaunchOrigin::Package,
            });
        }
        let exe: &PathBuf = info.exe_path.as_ref().map_err(|_| StartError::NoExePath)?;
        let running_directory: Option<PathBuf> = info.current_dir.as_ref().ok().cloned();
        if let Some(entry) = AutostartEntry::find_for(autostart, exe) {
            return Ok(Self {
                program: exe.clone(),
                arguments: entry.arguments.clone(),
                directory: entry.directory.clone().or(running_directory),
                origin: LaunchOrigin::Autostart,
            });
        }
        let arguments: &str = info.command_line.as_deref().map_or("", |line: &str| split_command_line(line).1);
        Ok(Self {
            program: exe.clone(),
            arguments: arguments.to_owned(),
            directory: running_directory,
            origin: LaunchOrigin::Running,
        })
    }

    /// Starts the app. Nothing of GameFocus is inherited: no handles, no console.
    ///
    /// # Errors
    ///
    /// Fails when Windows refuses to start the process.
    pub(crate) fn start(&self) -> Result<(), StartError> {
        let program: HSTRING = HSTRING::from(self.program.as_os_str());
        let mut line: Vec<u16> = format!("\"{}\" {}", self.program.display(), self.arguments)
            .trim_end()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let directory: Option<HSTRING> =
            self.directory.as_ref().map(|directory: &PathBuf| HSTRING::from(directory.as_os_str()));
        let startup: STARTUPINFOW = STARTUPINFOW {
            cb: u32::try_from(size_of::<STARTUPINFOW>())
                .map_err(|_| StartError::Spawn(windows::core::Error::empty()))?,
            ..Default::default()
        };
        let mut started: PROCESS_INFORMATION = PROCESS_INFORMATION::default();
        // SAFETY: `line` is a writable NUL-terminated buffer, as CreateProcessW needs; the strings outlive the call;
        // `startup` and `started` are valid. Handles are not inherited.
        unsafe {
            CreateProcessW(
                &program,
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                false,
                PROCESS_CREATION_FLAGS(0),
                None,
                directory.as_ref().map_or(PCWSTR::null(), |directory: &HSTRING| PCWSTR(directory.as_ptr())),
                &raw const startup,
                &raw mut started,
            )
        }
        .map_err(StartError::Spawn)?;
        // SAFETY: the handles were just returned to us and are owned only here; dropping closes them.
        drop(unsafe { (Owned::new(started.hProcess), Owned::new(started.hThread)) });
        Ok(())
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
    Spawn(#[source] windows::core::Error),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autostart::Source;

    /// A launch read from a running process, with its directory and command line.
    fn running(exe: &str, line: &str) -> LaunchInfo {
        LaunchInfo {
            exe_path: Ok(PathBuf::from(exe)),
            command_line: Ok(line.to_owned()),
            current_dir: Ok(PathBuf::from(r"C:\Run")),
            elevated: Ok(false),
            app_user_model_id: Ok(None),
        }
    }

    /// An autostart entry of `program` with `arguments`.
    fn entry(program: &str, arguments: &str) -> AutostartEntry {
        AutostartEntry {
            source: Source::Run(String::from("x")),
            program: PathBuf::from(program),
            arguments: arguments.to_owned(),
            directory: None,
        }
    }

    /// The autostart entry's switches win over the running command line; its missing directory is the running one.
    #[test]
    fn prefers_autostart_arguments() {
        let info: LaunchInfo = running(r"C:\A\tg.exe", r#""C:\A\tg.exe""#);
        let launch: Launch = Launch::choose(&info, &[entry(r"C:\a\TG.EXE", "-autostart")]).expect("launch");
        assert_eq!(launch.arguments, "-autostart");
        assert_eq!(launch.origin, LaunchOrigin::Autostart);
        assert_eq!(launch.directory, Some(PathBuf::from(r"C:\Run")));
    }

    /// Without an autostart entry the running process's arguments are used, or none.
    #[test]
    fn falls_back_to_running_arguments() {
        let info: LaunchInfo = running(r"C:\A\ad.exe", r#""C:\A\ad.exe" --control"#);
        let launch: Launch = Launch::choose(&info, &[entry(r"C:\B\other.exe", "-x")]).expect("launch");
        assert_eq!((launch.arguments.as_str(), launch.origin), ("--control", LaunchOrigin::Running));
        let bare: LaunchInfo = running(r"C:\A\rm.exe", r#""C:\A\rm.exe" "#);
        assert_eq!(Launch::choose(&bare, &[]).expect("launch").arguments, "");
    }

    /// An MSIX app is started through its application id, whatever its command line.
    #[test]
    fn starts_packages_by_app_id() {
        let mut info: LaunchInfo = running(r"C:\Apps\Claude.exe", "x");
        info.app_user_model_id = Ok(Some(String::from("Claude_abc!Claude")));
        let launch: Launch = Launch::choose(&info, &[]).expect("launch");
        assert!(launch.program.ends_with("explorer.exe"));
        assert_eq!(launch.arguments, r"shell:AppsFolder\Claude_abc!Claude");
        assert_eq!(launch.origin, LaunchOrigin::Package);
    }

    /// Closes and restarts the user's background apps one by one and reports what happened; run by hand:
    /// `cargo test live_close_and_start -- --ignored --nocapture --test-threads=1 > <file>` (a file, not a pipe).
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
                crate::autostart::same_file(&group.exe_path, std::path::Path::new(&target))
            }
        };
        // `GAMEFOCUS_ONLY=<part of a path>` limits the run to the matching targets.
        let only: String = std::env::var("GAMEFOCUS_ONLY").unwrap_or_default().to_lowercase();
        let autostart: Vec<AutostartEntry> = AutostartEntry::list_all();
        for target in targets.into_iter().filter(|target: &&str| target.to_lowercase().contains(&only)) {
            println!("== {target}");
            let groups: Vec<ExeGroup> = ExeGroup::running_in_own_session().expect("process list");
            let Some(group) = groups.iter().find(|group: &&ExeGroup| matches(group, target)) else {
                println!("   not running, skipped");
                continue;
            };
            let info: LaunchInfo = LaunchInfo::read(group.root_pid).expect("launch");
            let launch: Result<Launch, StartError> = Launch::choose(&info, &autostart);
            let before: AppWindows = AppWindows::of(&group.pids);
            println!(
                "   before: {} processes, windows visible {} (minimized {}), hidden {}; launch {:?}",
                group.pids.len(),
                before.visible.len(),
                before.minimized,
                before.hidden.len(),
                launch.as_ref().map_err(ToString::to_string)
            );
            let started: Instant = Instant::now();
            let outcome: Result<CloseOutcome, ProcessError> = close(group, GRACE);
            println!("   close: {outcome:?} after {:.1} s", started.elapsed().as_secs_f32());
            thread::sleep(Duration::from_secs(1));
            let restarted: Result<(), StartError> = launch.and_then(|launch: Launch| launch.start());
            println!("   start: {:?}", restarted.map_err(|error: StartError| error.to_string()));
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
