//! Closing and starting apps.
//!
//! Closing asks every top-level window of the app to close (WM_CLOSE) and terminates what is still running after a
//! grace period; starting uses the app's autostart switches, or the launch read from the running process.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    ERROR_DIRECTORY, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, HANDLE, HWND, LPARAM, WAIT_TIMEOUT, WIN32_ERROR,
    WPARAM,
};
use windows::Win32::Security::{
    DuplicateTokenEx, GetTokenInformation, SecurityImpersonation, TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_SESSIONID,
    TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_ELEVATION, TOKEN_ELEVATION_TYPE, TOKEN_INFORMATION_CLASS, TOKEN_QUERY,
    TokenElevation, TokenElevationType, TokenElevationTypeFull, TokenPrimary,
};
use windows::Win32::System::Threading::{
    CREATE_PROCESS_LOGON_FLAGS, CreateProcessW, CreateProcessWithTokenW, GetCurrentProcess, OpenProcess,
    OpenProcessToken, PROCESS_ACCESS_RIGHTS, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, STARTUPINFOW, TerminateProcess,
    WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetShellWindow, GetWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    PostMessageW, WM_CLOSE,
};
use windows::core::{BOOL, HSTRING, Owned, PCWSTR, PWSTR};

use crate::system::autostart::{AutostartEntry, split_command_line};
use crate::system::process::{ExeGroup, LaunchInfo, ProcessError};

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
    /// Its id.
    pid: u32,
    /// Handle with the rights to check, wait for and terminate the process.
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
/// and terminates the processes still running. Only processes that are still the app's are touched: an id of the
/// snapshot may have gone to another program since.
///
/// # Errors
///
/// Fails when a process still running cannot be terminated.
pub(crate) fn close(group: &ExeGroup, grace: Duration) -> Result<CloseOutcome, ProcessError> {
    // 1. Hold the processes, so the ids stay theirs until we are done, and keep those still of this app (same exe,
    // same session). Those already gone, or whose id another program has by now, are left alone.
    let access: PROCESS_ACCESS_RIGHTS = PROCESS_SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION;
    let held: Vec<HeldProcess> = group
        .pids
        .iter()
        .filter_map(|&pid: &u32| {
            // SAFETY: plain call; the handle is owned right away.
            unsafe { OpenProcess(access, false, pid) }.ok().map(|handle: HANDLE| HeldProcess {
                pid,
                // SAFETY: the handle was just opened and is owned only here.
                handle: unsafe { Owned::new(handle) },
            })
        })
        .filter(|process: &HeldProcess| group.still_owns(process.pid, *process.handle))
        .collect();
    // 2. Ask every top-level window of those processes to close.
    let pids: Vec<u32> = held.iter().map(|process: &HeldProcess| process.pid).collect();
    let windows: AppWindows = AppWindows::of(&pids);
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

/// Closes all `groups` at once (one thread each), so the whole closing takes one grace period, not one per app.
/// The results come in the order of `groups`.
pub(crate) fn close_all(groups: &[ExeGroup], grace: Duration) -> Vec<Result<CloseOutcome, ProcessError>> {
    thread::scope(|scope: &thread::Scope<'_, '_>| {
        let closing: Vec<thread::ScopedJoinHandle<'_, Result<CloseOutcome, ProcessError>>> =
            groups.iter().map(|group: &ExeGroup| scope.spawn(move || close(group, grace))).collect();
        closing
            .into_iter()
            .map(|handle: thread::ScopedJoinHandle<'_, Result<CloseOutcome, ProcessError>>| {
                handle.join().unwrap_or(Err(ProcessError::BadData("the closing thread panicked")))
            })
            .collect()
    })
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
    /// Given by the user (a game's exe or launcher, with arguments).
    User,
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
    /// Whether it ran with administrator rights, and so is started with them again.
    pub(crate) elevated: bool,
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
        // Rights that cannot be read are not given: never elevate what may have run without them.
        let elevated: bool = info.elevated.as_ref().is_ok_and(|elevated: &bool| *elevated);
        if let Ok(Some(app_id)) = &info.app_user_model_id {
            let windows: PathBuf =
                std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
            return Ok(Self {
                program: windows.join("explorer.exe"),
                arguments: format!(r"shell:AppsFolder\{app_id}"),
                directory: None,
                origin: LaunchOrigin::Package,
                elevated: false,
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
                elevated,
            });
        }
        let arguments: &str = info.command_line.as_deref().map_or("", |line: &str| split_command_line(line).1);
        Ok(Self {
            program: exe.clone(),
            arguments: arguments.to_owned(),
            directory: running_directory,
            origin: LaunchOrigin::Running,
            elevated,
        })
    }

    /// The launch of an exe that is not running (a background app chosen by its file): its autostart arguments if it has an
    /// entry, else none; its own folder as the directory; without administrator rights.
    pub(crate) fn of_file(exe: &Path, autostart: &[AutostartEntry]) -> Self {
        let entry: Option<&AutostartEntry> = AutostartEntry::find_for(autostart, exe);
        Self {
            program: exe.to_path_buf(),
            arguments: entry.map(|entry: &AutostartEntry| entry.arguments.clone()).unwrap_or_default(),
            directory: entry
                .and_then(|entry: &AutostartEntry| entry.directory.clone())
                .or_else(|| exe.parent().map(Path::to_path_buf)),
            origin: if entry.is_some() { LaunchOrigin::Autostart } else { LaunchOrigin::Running },
            elevated: false,
        }
    }

    /// The launch the user gave: `program` with `arguments`, in the program's folder, with administrator rights when
    /// `elevated`, else with the user's normal rights.
    pub(crate) fn given(program: &Path, arguments: &str, elevated: bool) -> Self {
        Self {
            program: program.to_path_buf(),
            arguments: arguments.trim().to_owned(),
            directory: program.parent().map(Path::to_path_buf),
            origin: LaunchOrigin::User,
            elevated,
        }
    }

    /// What Windows' refusal `error` to start the app means: no such program (or folder to start it in), told apart
    /// as the user can do something about it, or another refusal. Nothing is checked before starting: the file could
    /// go between the check and the start; Windows' answer is the one that counts.
    fn refused(&self, error: windows::core::Error) -> StartError {
        let is = |code: WIN32_ERROR| -> bool { error.code() == code.to_hresult() };
        if is(ERROR_DIRECTORY) {
            // The folder to start in is gone (the program may be there).
            StartError::NotFound(self.directory.clone().unwrap_or_else(|| self.program.clone()))
        } else if is(ERROR_FILE_NOT_FOUND) || is(ERROR_PATH_NOT_FOUND) {
            StartError::NotFound(self.program.clone())
        } else {
            StartError::Spawn(error)
        }
    }

    /// Starts the app: with administrator rights (GameFocus's own) when it ran with them, else with the rights of the
    /// signed-in user's desktop (Explorer's). Nothing of GameFocus is inherited: no handles, no console.
    ///
    /// # Errors
    ///
    /// Fails when Windows refuses to start the process, or the desktop's rights cannot be had.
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
        let directory: PCWSTR =
            directory.as_ref().map_or(PCWSTR::null(), |directory: &HSTRING| PCWSTR(directory.as_ptr()));
        let mut started: PROCESS_INFORMATION = PROCESS_INFORMATION::default();
        if self.elevated {
            // SAFETY: `line` is a writable NUL-terminated buffer, as CreateProcessW needs; the strings outlive the
            // call; `startup` and `started` are valid. Handles are not inherited.
            unsafe {
                CreateProcessW(
                    &program,
                    Some(PWSTR(line.as_mut_ptr())),
                    None,
                    None,
                    false,
                    PROCESS_CREATION_FLAGS(0),
                    None,
                    directory,
                    &raw const startup,
                    &raw mut started,
                )
            }
            .map_err(|error: windows::core::Error| self.refused(error))?;
        } else {
            let token: Owned<HANDLE> = desktop_token()?;
            // SAFETY: as above; `token` is a primary token owned for the call. CreateProcessWithTokenW never
            // inherits handles.
            unsafe {
                CreateProcessWithTokenW(
                    *token,
                    CREATE_PROCESS_LOGON_FLAGS(0),
                    &program,
                    Some(PWSTR(line.as_mut_ptr())),
                    PROCESS_CREATION_FLAGS(0),
                    None,
                    directory,
                    &raw const startup,
                    &raw mut started,
                )
            }
            .map_err(|error: windows::core::Error| self.refused(error))?;
        }
        // SAFETY: the handles were just returned to us and are owned only here; dropping closes them.
        drop(unsafe { (Owned::new(started.hProcess), Owned::new(started.hThread)) });
        Ok(())
    }
}

/// A primary token with the rights of the signed-in user's desktop: a copy of the shell's (Explorer's) token.
///
/// The shell is checked to give ordinary rights: an Explorer restarted with administrator rights (from an elevated
/// Task Manager) would pass them on. Where UAC is off, every program of the administrator has them anyway.
///
/// # Errors
///
/// Fails when there is no shell window, its token cannot be copied, or it has administrator rights while GameFocus's
/// come from UAC.
fn desktop_token() -> Result<Owned<HANDLE>, StartError> {
    let pid: u32 = shell_pid().ok_or(StartError::NoDesktop)?;
    // SAFETY: plain call; the handle is owned right away.
    let process: Owned<HANDLE> =
        unsafe { Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map_err(StartError::Spawn)?) };
    // The id read before opening may have gone to another program meanwhile; held open now, it can't change hands.
    if shell_pid() != Some(pid) {
        return Err(StartError::NoDesktop);
    }
    let mut token: HANDLE = HANDLE::default();
    // SAFETY: `process` is an open process handle; `token` is a valid out pointer, owned right after.
    unsafe { OpenProcessToken(*process, TOKEN_DUPLICATE, &raw mut token) }.map_err(StartError::Spawn)?;
    // SAFETY: the token was just opened and is owned only here.
    let token: Owned<HANDLE> = unsafe { Owned::new(token) };
    let mut primary: HANDLE = HANDLE::default();
    // SAFETY: `token` is open with TOKEN_DUPLICATE; `primary` is a valid out pointer, owned right after.
    unsafe {
        DuplicateTokenEx(
            *token,
            TOKEN_ASSIGN_PRIMARY | TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ADJUST_DEFAULT | TOKEN_ADJUST_SESSIONID,
            None,
            SecurityImpersonation,
            TokenPrimary,
            &raw mut primary,
        )
    }
    .map_err(StartError::Spawn)?;
    // SAFETY: the token was just made and is owned only here.
    let primary: Owned<HANDLE> = unsafe { Owned::new(primary) };
    let desktop_elevated: bool = token_information::<TOKEN_ELEVATION>(*primary, TokenElevation)
        .map_err(StartError::Spawn)?
        .TokenIsElevated
        != 0;
    let mut own: HANDLE = HANDLE::default();
    // SAFETY: the pseudo handle of this process needs no closing; `own` is a valid out pointer, owned right after.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut own) }.map_err(StartError::Spawn)?;
    // SAFETY: the token was just opened and is owned only here.
    let own: Owned<HANDLE> = unsafe { Owned::new(own) };
    let own_type: TOKEN_ELEVATION_TYPE =
        token_information::<TOKEN_ELEVATION_TYPE>(*own, TokenElevationType).map_err(StartError::Spawn)?;
    if !gives_ordinary_rights(desktop_elevated, own_type) {
        return Err(StartError::DesktopElevated);
    }
    Ok(primary)
}

/// The process id of the shell (the desktop's Explorer), `None` when no shell runs.
fn shell_pid() -> Option<u32> {
    // SAFETY: plain query; a null window means no shell runs.
    let shell: HWND = unsafe { GetShellWindow() };
    if shell.is_invalid() {
        return None;
    }
    let mut pid: u32 = 0;
    // SAFETY: `shell` is a window handle; `pid` is a valid out pointer.
    unsafe { GetWindowThreadProcessId(shell, Some(&raw mut pid)) };
    (pid != 0).then_some(pid)
}

/// Whether the shell's token gives the ordinary rights a program that ran without administrator rights must get back:
/// it is not elevated, or GameFocus's own token is not a UAC-elevated one (UAC off, the built-in Administrator), so
/// there are no other rights to give.
fn gives_ordinary_rights(desktop_elevated: bool, own_type: TOKEN_ELEVATION_TYPE) -> bool {
    !desktop_elevated || own_type != TokenElevationTypeFull
}

/// The fixed-size information `class` of the token `token` (opened with `TOKEN_QUERY`), as `T`.
///
/// # Errors
///
/// Fails when Windows refuses the query.
fn token_information<T: Default>(token: HANDLE, class: TOKEN_INFORMATION_CLASS) -> windows::core::Result<T> {
    let mut value: T = T::default();
    let size: u32 = u32::try_from(size_of::<T>()).map_err(|_| windows::core::Error::empty())?;
    let mut returned: u32 = 0;
    // SAFETY: `value` is a buffer of `size` bytes; the caller passes a `T` that is the class's fixed-size structure.
    unsafe { GetTokenInformation(token, class, Some((&raw mut value).cast()), size, &raw mut returned) }?;
    Ok(value)
}

/// A failure to start an app.
#[derive(Debug, thiserror::Error)]
pub(crate) enum StartError {
    /// The exe path of the app was never read.
    #[error("the exe path of the app is unknown")]
    NoExePath,
    /// No desktop (Explorer) runs, whose rights an app without administrator rights is started with.
    #[error("no desktop to start the app with ordinary rights")]
    NoDesktop,
    /// The desktop (Explorer) runs with administrator rights: it can't give an app ordinary ones.
    #[error("the desktop runs with administrator rights")]
    DesktopElevated,
    /// The program, or the folder it starts in, is not there (removed, renamed, its drive gone).
    #[error("{} is not there", .0.display())]
    NotFound(PathBuf),
    /// Windows refused to start the process.
    #[error("{0}")]
    Spawn(#[source] windows::core::Error),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::autostart::Source;

    /// An elevated shell is refused only where GameFocus's rights come from UAC (a split token).
    #[test]
    fn an_elevated_desktop_gives_no_ordinary_rights_under_uac() {
        use windows::Win32::Security::{TokenElevationTypeDefault, TokenElevationTypeLimited};
        assert!(gives_ordinary_rights(false, TokenElevationTypeFull));
        assert!(!gives_ordinary_rights(true, TokenElevationTypeFull));
        assert!(gives_ordinary_rights(true, TokenElevationTypeDefault));
        assert!(gives_ordinary_rights(false, TokenElevationTypeLimited));
    }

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

    /// Starts Character Map with the desktop's rights (Explorer's token) and closes it again; run by hand:
    /// `cargo test live_start_with_desktop_rights -- --ignored --nocapture`.
    #[test]
    #[ignore = "starts and closes Character Map"]
    fn live_start_with_desktop_rights() {
        let charmap: PathBuf = PathBuf::from(r"C:\Windows\System32\charmap.exe");
        let mut launch: Launch = Launch::of_file(&charmap, &[]);
        launch.elevated = false;
        launch.start().expect("started with the desktop's rights");
        thread::sleep(Duration::from_secs(2));
        let groups: Vec<ExeGroup> = ExeGroup::running_in_own_session().expect("process list");
        let group: &ExeGroup = groups
            .iter()
            .find(|group: &&ExeGroup| crate::system::autostart::same_file(&group.exe_path, &charmap))
            .expect("Character Map runs");
        let info: LaunchInfo = LaunchInfo::read(group.root_pid).expect("launch");
        println!("Character Map elevated: {:?}", info.elevated.map_err(|error: ProcessError| error.to_string()));
        println!("closed: {:?}", close(group, Duration::from_secs(3)));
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
                crate::system::autostart::same_file(&group.exe_path, std::path::Path::new(&target))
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

    /// A missing program, or a missing folder to start in, is told as such by Windows' refusal, with and without
    /// administrator rights; nothing starts.
    #[test]
    #[ignore = "calls CreateProcess on this PC (nothing starts)"]
    fn live_missing_files_are_told() {
        let windows: &Path = Path::new(r"C:\Windows");
        let gone_folder: PathBuf = PathBuf::from(r"C:\GameFocus-nowhere");
        let charmap: &Path = Path::new(r"C:\Windows\System32\charmap.exe");
        for elevated in [false, true] {
            // The exe is gone, its folder is there.
            let gone_exe: PathBuf = windows.join("GameFocus-nowhere.exe");
            let result: Result<(), StartError> = Launch::given(&gone_exe, "", elevated).start();
            assert!(matches!(result, Err(StartError::NotFound(ref path)) if *path == gone_exe), "{result:?}");
            // The whole folder is gone: Windows notices the folder to start in first.
            let result: Result<(), StartError> = Launch::given(&gone_folder.join("game.exe"), "", elevated).start();
            assert!(matches!(result, Err(StartError::NotFound(ref path)) if *path == gone_folder), "{result:?}");
            // The exe is there, the folder to start in is not.
            let mut launch: Launch = Launch::given(charmap, "", elevated);
            launch.directory = Some(gone_folder.clone());
            let result: Result<(), StartError> = launch.start();
            assert!(matches!(result, Err(StartError::NotFound(ref path)) if *path == gone_folder), "{result:?}");
        }
    }
}
