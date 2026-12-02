//! Autostart entries of other programs: the `Run` registry keys, the Startup folders and Task Scheduler sign-in tasks.
//!
//! An app's autostart entry holds the switches that make it start quietly (to the tray), so it is the preferred way
//! to start that app again.
#![allow(dead_code, reason = "prototype: used by the live test until the app is built")]

use std::fs::File;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{HANDLE, VARIANT_FALSE};
use windows::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile,
    STGM_READ,
};
use windows::Win32::System::TaskScheduler::{
    IExecAction, ITaskFolder, ITaskService, TASK_ACTION_EXEC, TASK_ACTION_TYPE, TASK_ENUM_HIDDEN, TASK_TRIGGER_LOGON,
    TASK_TRIGGER_TYPE2, TaskScheduler,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::{BSTR, HSTRING, Interface};

/// The `Run` keys read, under the current user and the machine (64- and 32-bit views).
const RUN_KEYS: [(&windows_registry::Key, &str); 3] = [
    (windows_registry::CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Run"),
    (windows_registry::LOCAL_MACHINE, r"Software\Microsoft\Windows\CurrentVersion\Run"),
    (windows_registry::LOCAL_MACHINE, r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run"),
];

/// Path of the Startup folder below `%APPDATA%` (the user's) and `%ProgramData%` (all users').
const STARTUP_FOLDER: &str = r"Microsoft\Windows\Start Menu\Programs\Startup";

/// Longest text read from a shortcut, in UTF-16 units.
const SHORTCUT_TEXT_UNITS: usize = 1024;

/// Where an autostart entry lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Source {
    /// A value of a `Run` registry key; the value name.
    Run(String),
    /// A shortcut in a Startup folder; its file.
    StartupFolder(PathBuf),
    /// A Task Scheduler task started at sign-in; its name.
    Task(String),
}

/// One program started with Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AutostartEntry {
    /// Where the entry lives.
    pub(crate) source: Source,
    /// The program it starts.
    pub(crate) program: PathBuf,
    /// The arguments it passes, as one command-line string.
    pub(crate) arguments: String,
    /// The working directory it sets, if any.
    pub(crate) directory: Option<PathBuf>,
}

impl AutostartEntry {
    /// Reads every autostart entry; a source that cannot be read is logged and skipped.
    pub(crate) fn list_all() -> Vec<Self> {
        let mut entries: Vec<Self> = Self::from_run_keys();
        let com: Option<ComGuard> = ComGuard::new();
        if com.is_some() {
            entries.extend(Self::from_startup_folders());
            match Self::from_tasks() {
                Ok(tasks) => entries.extend(tasks),
                Err(error) => log::warn!("Task Scheduler not read: {error}"),
            }
        }
        entries
    }

    /// The entry that starts the exe `exe` (the same file, under any name), if there is one.
    pub(crate) fn find_for<'a>(entries: &'a [Self], exe: &Path) -> Option<&'a Self> {
        entries.iter().find(|entry: &&Self| same_file(&entry.program, exe))
    }

    /// Entries of the `Run` keys.
    fn from_run_keys() -> Vec<Self> {
        let mut entries: Vec<Self> = Vec::new();
        for (root, path) in RUN_KEYS {
            let Ok(key) = root.open(path) else { continue };
            let Ok(values) = key.values() else { continue };
            for (name, value) in values {
                let Ok(line) = String::try_from(value) else { continue };
                let (program, arguments): (&str, &str) = split_command_line(&line);
                entries.push(Self {
                    source: Source::Run(name),
                    program: PathBuf::from(expand_variables(program, |name: &str| std::env::var(name).ok())),
                    arguments: arguments.to_owned(),
                    directory: None,
                });
            }
        }
        entries
    }

    /// Entries of the shortcuts in the user's and all users' Startup folders. COM must be initialized.
    fn from_startup_folders() -> Vec<Self> {
        let folders: Vec<PathBuf> = ["APPDATA", "ProgramData"]
            .iter()
            .filter_map(|variable: &&str| std::env::var_os(variable))
            .map(|base: std::ffi::OsString| PathBuf::from(base).join(STARTUP_FOLDER))
            .collect();
        let mut entries: Vec<Self> = Vec::new();
        for folder in folders {
            let Ok(files) = std::fs::read_dir(&folder) else { continue };
            for file in files.flatten().map(|file: std::fs::DirEntry| file.path()) {
                let is_shortcut: bool =
                    file.extension().is_some_and(|extension: &std::ffi::OsStr| extension.eq_ignore_ascii_case("lnk"));
                if !is_shortcut {
                    continue;
                }
                match read_shortcut(&file) {
                    Ok((program, arguments, directory)) => {
                        entries.push(Self { source: Source::StartupFolder(file), program, arguments, directory })
                    }
                    Err(error) => log::warn!("shortcut {} not read: {error}", file.display()),
                }
            }
        }
        entries
    }

    /// Entries of enabled Task Scheduler tasks with a sign-in trigger (`\Microsoft` left out). COM must be initialized.
    ///
    /// # Errors
    ///
    /// Fails when Task Scheduler cannot be reached.
    fn from_tasks() -> windows::core::Result<Vec<Self>> {
        // SAFETY: COM is initialized on this thread (`ComGuard`); the interface is released on drop.
        let service: ITaskService = unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)? };
        let empty: VARIANT = VARIANT::default();
        // SAFETY: plain COM calls with valid arguments.
        let root: ITaskFolder = unsafe {
            service.Connect(&empty, &empty, &empty, &empty)?;
            service.GetFolder(&BSTR::from("\\"))?
        };
        let mut entries: Vec<Self> = Vec::new();
        collect_tasks(&root, &mut entries)?;
        Ok(entries)
    }
}

/// Adds the sign-in tasks of `folder` and its subfolders (except `\Microsoft`) to `entries`.
///
/// # Errors
///
/// Fails when the folder cannot be listed; a single task that cannot be read is skipped.
fn collect_tasks(folder: &ITaskFolder, entries: &mut Vec<AutostartEntry>) -> windows::core::Result<()> {
    // SAFETY: plain COM calls on a live folder; indices are 1-based and within `Count`.
    unsafe {
        let tasks = folder.GetTasks(TASK_ENUM_HIDDEN.0)?;
        for index in 1..=tasks.Count()? {
            let Ok(task) = tasks.get_Item(&VARIANT::from(index)) else { continue };
            if task
                .Enabled()
                .is_ok_and(|enabled: windows::Win32::Foundation::VARIANT_BOOL| enabled == VARIANT_FALSE)
            {
                continue;
            }
            let Ok(definition) = task.Definition() else { continue };
            let Ok(triggers) = definition.Triggers() else { continue };
            let mut at_sign_in: bool = false;
            let mut trigger_count: i32 = 0;
            triggers.Count(&raw mut trigger_count)?;
            for trigger_index in 1..=trigger_count {
                let Ok(trigger) = triggers.get_Item(trigger_index) else { continue };
                let mut kind: TASK_TRIGGER_TYPE2 = TASK_TRIGGER_TYPE2::default();
                if trigger.Type(&raw mut kind).is_ok() && kind == TASK_TRIGGER_LOGON {
                    at_sign_in = true;
                }
            }
            if !at_sign_in {
                continue;
            }
            let name: String = task.Name().map(|name: BSTR| name.to_string()).unwrap_or_default();
            let Ok(actions) = definition.Actions() else { continue };
            let mut action_count: i32 = 0;
            actions.Count(&raw mut action_count)?;
            for action_index in 1..=action_count {
                let Ok(action) = actions.get_Item(action_index) else { continue };
                let mut kind: TASK_ACTION_TYPE = TASK_ACTION_TYPE::default();
                if action.Type(&raw mut kind).is_err() || kind != TASK_ACTION_EXEC {
                    continue;
                }
                let Ok(exec) = action.cast::<IExecAction>() else { continue };
                let (mut path, mut arguments, mut directory): (BSTR, BSTR, BSTR) =
                    (BSTR::new(), BSTR::new(), BSTR::new());
                if exec.Path(&raw mut path).is_err() {
                    continue;
                }
                let _ = exec.Arguments(&raw mut arguments);
                let _ = exec.WorkingDirectory(&raw mut directory);
                let lookup = |variable: &str| std::env::var(variable).ok();
                let directory: String = expand_variables(&directory.to_string(), lookup);
                entries.push(AutostartEntry {
                    source: Source::Task(name.clone()),
                    program: PathBuf::from(expand_variables(path.to_string().trim_matches('"'), lookup)),
                    arguments: arguments.to_string().trim().to_owned(),
                    directory: (!directory.is_empty()).then(|| PathBuf::from(directory)),
                });
            }
        }
        let folders = folder.GetFolders(0)?;
        for index in 1..=folders.Count()? {
            let Ok(subfolder) = folders.get_Item(&VARIANT::from(index)) else { continue };
            let is_microsoft: bool =
                subfolder.Path().is_ok_and(|path: BSTR| path.to_string().eq_ignore_ascii_case(r"\Microsoft"));
            if !is_microsoft {
                collect_tasks(&subfolder, entries)?;
            }
        }
    }
    Ok(())
}

/// Target, arguments and working directory of the shortcut `file`. COM must be initialized.
///
/// # Errors
///
/// Fails when the shortcut cannot be loaded or has no target path.
fn read_shortcut(file: &Path) -> windows::core::Result<(PathBuf, String, Option<PathBuf>)> {
    // SAFETY: COM is initialized on this thread; interfaces are released on drop; buffers are sized slices.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.cast::<IPersistFile>()?.Load(&HSTRING::from(file.as_os_str()), STGM_READ)?;
        let mut target: Vec<u16> = vec![0; SHORTCUT_TEXT_UNITS];
        link.GetPath(&mut target, std::ptr::null_mut(), 0)?;
        let mut arguments: Vec<u16> = vec![0; SHORTCUT_TEXT_UNITS];
        link.GetArguments(&mut arguments)?;
        let mut directory: Vec<u16> = vec![0; SHORTCUT_TEXT_UNITS];
        let directory: String =
            if link.GetWorkingDirectory(&mut directory).is_ok() { text_until_nul(&directory) } else { String::new() };
        Ok((
            PathBuf::from(text_until_nul(&target)),
            text_until_nul(&arguments).trim().to_owned(),
            (!directory.is_empty()).then(|| PathBuf::from(directory)),
        ))
    }
}

/// COM initialized on this thread for as long as the guard lives.
struct ComGuard;

impl ComGuard {
    /// Initializes COM on this thread; `None` when it fails.
    fn new() -> Option<Self> {
        // SAFETY: plain call; balanced by `CoUninitialize` in `drop` only when it succeeded.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok().then_some(Self)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        // SAFETY: balances the successful `CoInitializeEx` of `new` on this thread.
        unsafe { CoUninitialize() };
    }
}

/// Splits a command line into its program and its arguments.
///
/// The program is the quoted part, or — unquoted — the text up to the first `.exe` that ends a word (paths with spaces
/// are often left unquoted in `Run` values), or up to the first space.
pub(crate) fn split_command_line(line: &str) -> (&str, &str) {
    let line: &str = line.trim();
    if let Some(quoted) = line.strip_prefix('"') {
        return match quoted.split_once('"') {
            Some((program, rest)) => (program, rest.trim()),
            None => (quoted, ""),
        };
    }
    let lower: String = line.to_ascii_lowercase();
    let exe_end: Option<usize> = lower
        .match_indices(".exe")
        .map(|(start, _): (usize, &str)| start.saturating_add(4))
        .find(|&end: &usize| lower.get(end..).is_some_and(|rest: &str| rest.is_empty() || rest.starts_with(' ')));
    let end: usize = exe_end.or_else(|| line.find(' ')).unwrap_or(line.len());
    let (program, rest): (&str, &str) = line.split_at(end);
    (program, rest.trim())
}

/// `text` with every `%NAME%` replaced by `lookup(NAME)`; unknown names are kept as written.
fn expand_variables(text: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut result: String = String::new();
    let mut rest: &str = text;
    while let Some((before, after)) = rest.split_once('%') {
        result.push_str(before);
        match after.split_once('%') {
            Some((name, tail)) => {
                match lookup(name) {
                    Some(value) => result.push_str(&value),
                    None => {
                        result.push('%');
                        result.push_str(name);
                        result.push('%');
                    }
                }
                rest = tail;
            }
            None => {
                result.push('%');
                rest = after;
            }
        }
    }
    result.push_str(rest);
    result
}

/// Text of a NUL-terminated UTF-16 buffer.
fn text_until_nul(units: &[u16]) -> String {
    let end: usize = units.iter().position(|&unit: &u16| unit == 0).unwrap_or(units.len());
    String::from_utf16_lossy(units.get(..end).unwrap_or_default())
}

/// Whether two paths name the same file: the same path ignoring case, or the same file under two names (hard links).
pub(crate) fn same_file(left: &Path, right: &Path) -> bool {
    if left.to_string_lossy().to_lowercase() == right.to_string_lossy().to_lowercase() {
        return true;
    }
    match (file_key(left), file_key(right)) {
        (Some(left), Some(right)) => left == right,
        _ => false,
    }
}

/// The volume serial number and file index of `path`: equal for all names of one file.
pub(crate) fn file_key(path: &Path) -> Option<(u32, u32, u32)> {
    let file: File = File::open(path).ok()?;
    let mut information: BY_HANDLE_FILE_INFORMATION = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle belongs to `file`, alive for the call; `information` is a valid out pointer.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &raw mut information) }.ok()?;
    Some((information.dwVolumeSerialNumber, information.nFileIndexHigh, information.nFileIndexLow))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Quoted, unquoted with spaces, and argument-less command lines are split at the program.
    #[test]
    fn splits_program_from_arguments() {
        assert_eq!(split_command_line(r#""C:\My Apps\a.exe" --hidden"#), (r"C:\My Apps\a.exe", "--hidden"));
        assert_eq!(
            split_command_line(r"C:\Program Files\Nextcloud\nextcloud.exe"),
            (r"C:\Program Files\Nextcloud\nextcloud.exe", "")
        );
        assert_eq!(split_command_line(r"C:\Program Files\x.exe /run /hide"), (r"C:\Program Files\x.exe", "/run /hide"));
        assert_eq!(split_command_line(r"C:\Tools\a.executor.exe -q"), (r"C:\Tools\a.executor.exe", "-q"));
        assert_eq!(split_command_line("tool -x"), ("tool", "-x"));
    }

    /// Known variables are expanded, unknown ones and lone percent signs kept.
    #[test]
    fn expands_known_variables_only() {
        let lookup = |name: &str| (name == "ProgramFiles").then(|| String::from(r"C:\Program Files"));
        assert_eq!(expand_variables(r"%ProgramFiles%\a.exe", lookup), r"C:\Program Files\a.exe");
        assert_eq!(expand_variables("%NOPE%\\b 50%", lookup), "%NOPE%\\b 50%");
    }

    /// The two names of HWiNFO's hard link are one file; run by hand on a PC with HWiNFO.
    #[test]
    #[ignore = "needs HWiNFO installed"]
    fn hard_links_are_one_file() {
        assert!(same_file(
            Path::new(r"C:\Program Files\HWiNFO\HWiNFO.exe"),
            Path::new(r"C:\Program Files\HWiNFO\HWiNFO64.exe")
        ));
    }

    /// Prints every autostart entry found on this PC; run by hand:
    /// `cargo test live_autostart -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the real autostart entries of this PC"]
    fn live_autostart() {
        for entry in AutostartEntry::list_all() {
            println!(
                "{:?}\n    {} | {} | {:?}",
                entry.source,
                entry.program.display(),
                entry.arguments,
                entry.directory
            );
        }
    }
}
