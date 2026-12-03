//! Running processes: the list, and how each one was launched.
//!
//! The list comes from a Toolhelp snapshot; the launch (exe path, command line, current directory, rights, MSIX
//! package) is read from one process on demand.

use std::ffi::OsString;
use std::mem::offset_of;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use windows::Wdk::System::Threading::{
    NtQueryInformationProcess, PROCESSINFOCLASS, ProcessBasicInformation, ProcessCommandLineInformation,
};
use windows::Win32::Foundation::{
    APPMODEL_ERROR_NO_APPLICATION, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, HANDLE, NTSTATUS,
    STATUS_INFO_LENGTH_MISMATCH,
};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    OpenProcess, OpenProcessToken, PEB, PROCESS_ACCESS_RIGHTS, PROCESS_BASIC_INFORMATION, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ, QueryFullProcessImageNameW,
};
use windows::core::{Owned, PWSTR};

/// Offset of `CurrentDirectory.DosPath` (a `UNICODE_STRING`) in a 64-bit `RTL_USER_PROCESS_PARAMETERS`, in bytes.
///
/// The field is undocumented (hidden in `Reserved2` of the public struct); the layout is stable since Windows XP x64.
const CURRENT_DIRECTORY_OFFSET: usize = 0x38;

/// Size of a 64-bit `UNICODE_STRING` in another process's memory, in bytes.
const UNICODE_STRING_SIZE: usize = 16;

/// Longest path `QueryFullProcessImageNameW` can return, in UTF-16 units.
const MAX_PATH_UNITS: u32 = 32_768;

/// A failure while reading processes.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ProcessError {
    /// A Win32 call failed.
    #[error("{call} failed: {source}")]
    Win32 {
        /// The function that failed.
        call: &'static str,
        /// The error Windows returned.
        #[source]
        source: windows::core::Error,
    },
    /// A native (`Nt*`) call returned a failure status.
    #[error("{call} failed with status {status:#010x}")]
    Native {
        /// The function that failed.
        call: &'static str,
        /// The `NTSTATUS` it returned.
        status: i32,
    },
    /// Data read from the process does not hold what was expected.
    #[error("unexpected data in the process: {0}")]
    BadData(&'static str),
}

impl ProcessError {
    /// The reason as the user is told it: Windows' own text (in the language of Windows), without the name of the call.
    pub(crate) fn reason(&self) -> String {
        match self {
            Self::Win32 { source, .. } => source.to_string(),
            Self::Native { status, .. } => format!("NTSTATUS {status:#010x}"),
            Self::BadData(what) => (*what).to_owned(),
        }
    }

    /// Wraps a Win32 error of `call`.
    fn win32(call: &'static str) -> impl FnOnce(windows::core::Error) -> Self {
        move |source: windows::core::Error| Self::Win32 { call, source }
    }
}

/// One process from the system-wide list.
#[derive(Debug, Clone)]
pub(crate) struct ProcessEntry {
    /// Process id.
    pub(crate) pid: u32,
    /// ID of the process that started it (may no longer exist, or be reused).
    pub(crate) parent_pid: u32,
}

impl ProcessEntry {
    /// Lists all running processes.
    ///
    /// # Errors
    ///
    /// Fails when the Toolhelp snapshot cannot be taken.
    pub(crate) fn list_all() -> Result<Vec<Self>, ProcessError> {
        // SAFETY: plain call; the returned handle is owned by `Owned` and closed on drop.
        let snapshot: Owned<HANDLE> = unsafe {
            Owned::new(
                CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
                    .map_err(ProcessError::win32("CreateToolhelp32Snapshot"))?,
            )
        };
        let mut entry: PROCESSENTRY32W = PROCESSENTRY32W {
            dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).map_err(|_| ProcessError::BadData("entry size"))?,
            ..Default::default()
        };
        let mut processes: Vec<Self> = Vec::new();
        // SAFETY: `entry` is a valid PROCESSENTRY32W with `dwSize` set; the snapshot handle is alive.
        let mut next: windows::core::Result<()> = unsafe { Process32FirstW(*snapshot, &raw mut entry) };
        while next.is_ok() {
            processes.push(Self { pid: entry.th32ProcessID, parent_pid: entry.th32ParentProcessID });
            // SAFETY: as above.
            next = unsafe { Process32NextW(*snapshot, &raw mut entry) };
        }
        Ok(processes)
    }

    /// The Remote Desktop session the process runs in (the user's desktop session, or 0 for services).
    ///
    /// # Errors
    ///
    /// Fails when the process is gone or its session cannot be read.
    pub(crate) fn session_id(&self) -> Result<u32, ProcessError> {
        let mut session: u32 = 0;
        // SAFETY: `session` is a valid out pointer.
        unsafe { ProcessIdToSessionId(self.pid, &raw mut session) }
            .map_err(ProcessError::win32("ProcessIdToSessionId"))?;
        Ok(session)
    }
}

/// How a process was launched, read from the running process; each part is read on its own and may fail on its own.
#[derive(Debug)]
pub(crate) struct LaunchInfo {
    /// Full path of the exe.
    pub(crate) exe_path: Result<PathBuf, ProcessError>,
    /// The command line it was started with, exe included.
    pub(crate) command_line: Result<String, ProcessError>,
    /// Its current directory (as it is now, normally the one it was started in).
    pub(crate) current_dir: Result<PathBuf, ProcessError>,
    /// Whether it runs with administrator rights.
    pub(crate) elevated: Result<bool, ProcessError>,
    /// The MSIX application id (AUMID), `None` for a normal (unpackaged) exe.
    pub(crate) app_user_model_id: Result<Option<String>, ProcessError>,
}

impl LaunchInfo {
    /// Reads the launch of process `pid`.
    ///
    /// # Errors
    ///
    /// Fails only when the process cannot be opened at all; failures of single parts are kept in their fields.
    pub(crate) fn read(pid: u32) -> Result<Self, ProcessError> {
        // Memory reads need PROCESS_VM_READ, which protected processes refuse; then everything else is still read.
        let full: Result<OpenedProcess, ProcessError> =
            OpenedProcess::open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ);
        let process: OpenedProcess = match full {
            Ok(process) => process,
            Err(_) => OpenedProcess::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?,
        };
        Ok(Self {
            exe_path: process.exe_path(),
            command_line: process.command_line(),
            current_dir: process.current_dir(),
            elevated: process.is_elevated(),
            app_user_model_id: process.app_user_model_id(),
        })
    }
}

/// An open handle to another process.
struct OpenedProcess {
    /// The process handle, closed on drop.
    handle: Owned<HANDLE>,
}

impl OpenedProcess {
    /// Opens process `pid` with `access`.
    ///
    /// # Errors
    ///
    /// Fails when the process is gone or refuses that access.
    fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Result<Self, ProcessError> {
        // SAFETY: plain call; the handle is owned by `Owned` and closed on drop.
        let handle: Owned<HANDLE> =
            unsafe { Owned::new(OpenProcess(access, false, pid).map_err(ProcessError::win32("OpenProcess"))?) };
        Ok(Self { handle })
    }

    /// Full path of the process's exe.
    ///
    /// # Errors
    ///
    /// Fails when Windows cannot give the path.
    fn exe_path(&self) -> Result<PathBuf, ProcessError> {
        image_path(*self.handle)
    }

    /// The command line the process was started with, repaired when the process overwrote it in memory.
    ///
    /// # Errors
    ///
    /// Fails when the native query fails or returns a malformed string.
    fn command_line(&self) -> Result<String, ProcessError> {
        let buffer: Vec<u64> = self.query_variable(ProcessCommandLineInformation, "command line")?;
        let units: &[u16] = unicode_string_in(&buffer).ok_or(ProcessError::BadData("command line string"))?;
        Ok(repair_command_line(&String::from_utf16_lossy(units)))
    }

    /// The process's current directory, read from its process parameters in the PEB.
    ///
    /// # Errors
    ///
    /// Fails when the process memory cannot be read (no `PROCESS_VM_READ`, a protected process).
    fn current_dir(&self) -> Result<PathBuf, ProcessError> {
        // 1. Where the PEB is.
        let mut basic: PROCESS_BASIC_INFORMATION = PROCESS_BASIC_INFORMATION::default();
        let size: u32 = u32::try_from(size_of::<PROCESS_BASIC_INFORMATION>())
            .map_err(|_| ProcessError::BadData("basic information size"))?;
        let mut returned: u32 = 0;
        // SAFETY: `basic` is a buffer of `size` bytes; `returned` is a valid out pointer.
        let status: NTSTATUS = unsafe {
            NtQueryInformationProcess(
                *self.handle,
                ProcessBasicInformation,
                (&raw mut basic).cast(),
                size,
                &raw mut returned,
            )
        };
        check_status(status, "NtQueryInformationProcess(basic)")?;
        // 2. The PEB's pointer to the process parameters.
        let peb: usize = basic.PebBaseAddress as usize;
        let parameters_field: usize =
            peb.checked_add(offset_of!(PEB, ProcessParameters)).ok_or(ProcessError::BadData("PEB address"))?;
        let parameters: usize = usize::from_le_bytes(self.read_array::<8>(parameters_field)?);
        // 3. The `UNICODE_STRING` of the current directory, then its text.
        let directory_field: usize = parameters
            .checked_add(CURRENT_DIRECTORY_OFFSET)
            .ok_or(ProcessError::BadData("parameters address"))?;
        let (length, text): (usize, usize) =
            remote_unicode_string(self.read_array::<UNICODE_STRING_SIZE>(directory_field)?);
        let mut bytes: Vec<u8> = vec![0; length];
        self.read_into(text, &mut bytes)?;
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|pair: &[u8; 2]| u16::from_le_bytes(*pair)).collect();
        Ok(PathBuf::from(OsString::from_wide(&units)))
    }

    /// The memory the process holds for itself (private bytes), in bytes.
    ///
    /// # Errors
    ///
    /// Fails when Windows refuses the query.
    fn private_bytes(&self) -> Result<u64, ProcessError> {
        let mut counters: PROCESS_MEMORY_COUNTERS_EX = PROCESS_MEMORY_COUNTERS_EX {
            cb: u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX>())
                .map_err(|_| ProcessError::BadData("counters size"))?,
            ..Default::default()
        };
        // SAFETY: `counters` is a PROCESS_MEMORY_COUNTERS_EX of `cb` bytes, which the call may fill in full.
        unsafe { GetProcessMemoryInfo(*self.handle, (&raw mut counters).cast(), counters.cb) }
            .map_err(ProcessError::win32("GetProcessMemoryInfo"))?;
        Ok(u64::try_from(counters.PrivateUsage).unwrap_or(u64::MAX))
    }

    /// Whether the process's token is elevated (runs with administrator rights).
    ///
    /// # Errors
    ///
    /// Fails when the token cannot be opened or queried.
    fn is_elevated(&self) -> Result<bool, ProcessError> {
        let mut token_handle: HANDLE = HANDLE::default();
        // SAFETY: `token_handle` is a valid out pointer; it is owned right after.
        unsafe { OpenProcessToken(*self.handle, TOKEN_QUERY, &raw mut token_handle) }
            .map_err(ProcessError::win32("OpenProcessToken"))?;
        // SAFETY: the handle was just opened and is owned only here.
        let token: Owned<HANDLE> = unsafe { Owned::new(token_handle) };
        let mut elevation: TOKEN_ELEVATION = TOKEN_ELEVATION::default();
        let size: u32 =
            u32::try_from(size_of::<TOKEN_ELEVATION>()).map_err(|_| ProcessError::BadData("elevation size"))?;
        let mut returned: u32 = 0;
        // SAFETY: `elevation` is a buffer of `size` bytes; `returned` is a valid out pointer.
        unsafe {
            GetTokenInformation(*token, TokenElevation, Some((&raw mut elevation).cast()), size, &raw mut returned)
        }
        .map_err(ProcessError::win32("GetTokenInformation"))?;
        Ok(elevation.TokenIsElevated != 0)
    }

    /// The MSIX application id (AUMID) of the process, `None` when it is not a packaged app.
    ///
    /// # Errors
    ///
    /// Fails when Windows reports anything but "no package".
    fn app_user_model_id(&self) -> Result<Option<String>, ProcessError> {
        let mut length: u32 = 0;
        // SAFETY: a size query: no buffer, `length` is a valid out pointer.
        let first: windows::Win32::Foundation::WIN32_ERROR =
            unsafe { GetApplicationUserModelId(*self.handle, &raw mut length, None) };
        if first == APPMODEL_ERROR_NO_APPLICATION {
            return Ok(None);
        }
        if first != ERROR_INSUFFICIENT_BUFFER {
            return Err(ProcessError::Win32 { call: "GetApplicationUserModelId", source: first.into() });
        }
        let mut buffer: Vec<u16> = vec![0; length as usize];
        // SAFETY: `buffer` holds `length` UTF-16 units.
        let second: windows::Win32::Foundation::WIN32_ERROR =
            unsafe { GetApplicationUserModelId(*self.handle, &raw mut length, Some(PWSTR(buffer.as_mut_ptr()))) };
        if second != ERROR_SUCCESS {
            return Err(ProcessError::Win32 { call: "GetApplicationUserModelId", source: second.into() });
        }
        Ok(Some(from_wide_until_nul(&buffer)))
    }

    /// Runs a native query whose result size is not known in advance; the result is 8-byte aligned.
    ///
    /// # Errors
    ///
    /// Fails when the query fails.
    fn query_variable(&self, class: PROCESSINFOCLASS, what: &'static str) -> Result<Vec<u64>, ProcessError> {
        let mut needed: u32 = 0;
        // SAFETY: a size query with an empty buffer; `needed` is a valid out pointer.
        let status: NTSTATUS =
            unsafe { NtQueryInformationProcess(*self.handle, class, std::ptr::null_mut(), 0, &raw mut needed) };
        if status != STATUS_INFO_LENGTH_MISMATCH {
            check_status(status, what)?;
        }
        let words: usize = (needed as usize).div_ceil(8);
        let mut buffer: Vec<u64> = vec![0; words];
        let size: u32 = u32::try_from(words.saturating_mul(8)).map_err(|_| ProcessError::BadData(what))?;
        // SAFETY: `buffer` is `size` bytes long; `needed` is a valid out pointer.
        let status: NTSTATUS = unsafe {
            NtQueryInformationProcess(*self.handle, class, buffer.as_mut_ptr().cast(), size, &raw mut needed)
        };
        check_status(status, what)?;
        Ok(buffer)
    }

    /// Reads `N` bytes at `address` in the process.
    ///
    /// # Errors
    ///
    /// Fails when that memory cannot be read.
    fn read_array<const N: usize>(&self, address: usize) -> Result<[u8; N], ProcessError> {
        let mut bytes: [u8; N] = [0; N];
        self.read_into(address, &mut bytes)?;
        Ok(bytes)
    }

    /// Fills `bytes` from `address` in the process.
    ///
    /// # Errors
    ///
    /// Fails when that memory cannot be read in full.
    fn read_into(&self, address: usize, bytes: &mut [u8]) -> Result<(), ProcessError> {
        let mut read: usize = 0;
        // SAFETY: `bytes` is a writable buffer of `bytes.len()` bytes; the remote address is only read by the kernel,
        // which checks it.
        unsafe {
            ReadProcessMemory(
                *self.handle,
                address as *const core::ffi::c_void,
                bytes.as_mut_ptr().cast(),
                bytes.len(),
                Some(&raw mut read),
            )
        }
        .map_err(ProcessError::win32("ReadProcessMemory"))?;
        if read != bytes.len() {
            return Err(ProcessError::BadData("short memory read"));
        }
        Ok(())
    }
}

/// Full path of the exe of the process `handle` (opened with at least `PROCESS_QUERY_LIMITED_INFORMATION`).
///
/// # Errors
///
/// Fails when Windows cannot give the path.
fn image_path(handle: HANDLE) -> Result<PathBuf, ProcessError> {
    let mut buffer: Vec<u16> = vec![0; MAX_PATH_UNITS as usize];
    let mut length: u32 = MAX_PATH_UNITS;
    // SAFETY: `buffer` holds `length` UTF-16 units; `length` is a valid in/out pointer; the caller's handle is open.
    unsafe { QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &raw mut length) }
        .map_err(ProcessError::win32("QueryFullProcessImageNameW"))?;
    let path: &[u16] = buffer.get(..length as usize).ok_or(ProcessError::BadData("path length"))?;
    Ok(PathBuf::from(OsString::from_wide(path)))
}

/// Turns an `NTSTATUS` of `call` into a result.
///
/// # Errors
///
/// Fails for any failure status.
fn check_status(status: NTSTATUS, call: &'static str) -> Result<(), ProcessError> {
    if status.is_ok() { Ok(()) } else { Err(ProcessError::Native { call, status: status.0 }) }
}

/// A command line as it was before the process overwrote it in memory, as far as it can be told.
///
/// Some programs parse their command line in place (OpenVPN GUI turns the closing quote into NUL): the text is cut at
/// the first NUL, and an unclosed quote is closed.
fn repair_command_line(text: &str) -> String {
    let Some((head, _)) = text.split_once('\0') else {
        return text.to_owned();
    };
    let mut repaired: String = head.trim_end().to_owned();
    if repaired.matches('"').count() % 2 == 1 {
        repaired.push('"');
    }
    repaired
}

/// Text of a NUL-terminated UTF-16 buffer (all of it when there is no NUL).
fn from_wide_until_nul(units: &[u16]) -> String {
    let end: usize = units.iter().position(|&unit: &u16| unit == 0).unwrap_or(units.len());
    String::from_utf16_lossy(units.get(..end).unwrap_or_default())
}

/// The text of the `UNICODE_STRING` at the start of `buffer`, when its text pointer lies inside `buffer`.
///
/// `NtQueryInformationProcess` returns such a header followed by the text it points to.
fn unicode_string_in(buffer: &[u64]) -> Option<&[u16]> {
    let header: &[u64] = buffer.get(..2)?;
    let length_bytes: usize = usize::from(u16::try_from(header.first()? & 0xFFFF).ok()?);
    let text_address: usize = usize::try_from(*header.get(1)?).ok()?;
    let start: usize = buffer.as_ptr() as usize;
    let offset: usize = text_address.checked_sub(start)?;
    let end: usize = offset.checked_add(length_bytes)?;
    if !offset.is_multiple_of(2) || end > buffer.len().checked_mul(8)? {
        return None;
    }
    // SAFETY: the range from `offset` to `end` lies inside `buffer` (checked above) and is 2-byte aligned; `u16` has no invalid values.
    let units: &[u16] =
        unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>().add(offset).cast::<u16>(), length_bytes / 2) };
    Some(units)
}

/// Length in bytes and text address of a 64-bit `UNICODE_STRING` read from another process.
fn remote_unicode_string(bytes: [u8; UNICODE_STRING_SIZE]) -> (usize, usize) {
    let [l0, l1, _, _, _, _, _, _, a0, a1, a2, a3, a4, a5, a6, a7] = bytes;
    (usize::from(u16::from_le_bytes([l0, l1])), usize::from_le_bytes([a0, a1, a2, a3, a4, a5, a6, a7]))
}

/// The processes of one exe, as one app: a browser's or Electron app's many processes are one row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExeGroup {
    /// Full path of the exe.
    pub(crate) exe_path: PathBuf,
    /// The process started first: its parent is not a process of the same exe.
    pub(crate) root_pid: u32,
    /// All processes of the exe, the root included.
    pub(crate) pids: Vec<u32>,
}

impl ExeGroup {
    /// Groups processes (`pid`, `parent_pid`, exe path) by exe path, ignoring letter case, in the order first seen.
    pub(crate) fn group(processes: &[(u32, u32, PathBuf)]) -> Vec<Self> {
        let mut groups: Vec<Self> = Vec::new();
        for (pid, _, path) in processes {
            match groups.iter_mut().find(|group: &&mut Self| same_path(&group.exe_path, path)) {
                Some(group) => group.pids.push(*pid),
                None => groups.push(Self { exe_path: path.clone(), root_pid: *pid, pids: vec![*pid] }),
            }
        }
        // The root: a process whose parent is not in its own group.
        for group in &mut groups {
            let root: Option<u32> = processes
                .iter()
                .filter(|(pid, _, _)| group.pids.contains(pid))
                .find(|(_, parent, _)| !group.pids.contains(parent))
                .map(|(pid, _, _)| *pid);
            if let Some(root) = root {
                group.root_pid = root;
            }
        }
        groups
    }

    /// The apps running in this desktop session (services of session 0 left out), one group per exe.
    ///
    /// Processes whose exe path cannot be read are left out.
    ///
    /// # Errors
    ///
    /// Fails when the process list or this process's session cannot be read.
    pub(crate) fn running_in_own_session() -> Result<Vec<Self>, ProcessError> {
        Ok(Self::group(&own_session_processes()?))
    }

    /// Whether the process `pid`, open as `handle` (with at least `PROCESS_QUERY_LIMITED_INFORMATION`), is still one of
    /// this app: the same exe, in this desktop session. Process ids are reused: the id read in the snapshot may belong
    /// to another program by now. While the caller holds `handle`, the id can't change hands, so what is read here
    /// stays true for as long as the handle is held. A process that can't be read is not the app's own.
    pub(crate) fn still_owns(&self, pid: u32, handle: HANDLE) -> bool {
        let own_session: Result<u32, ProcessError> =
            ProcessEntry { pid: std::process::id(), parent_pid: 0 }.session_id();
        let session: Result<u32, ProcessError> = ProcessEntry { pid, parent_pid: 0 }.session_id();
        let same_session: bool = matches!((own_session, session), (Ok(own), Ok(other)) if own == other);
        same_session && image_path(handle).is_ok_and(|path: PathBuf| same_path(&path, &self.exe_path))
    }

    /// The memory the app's processes hold for themselves (private bytes, what closing it frees), in bytes; processes
    /// that cannot be read count as nothing.
    pub(crate) fn private_bytes(&self) -> u64 {
        private_bytes(&self.pids)
    }
}

/// The processes of this desktop session (services of session 0 left out): (`pid`, `parent_pid`, exe path); processes
/// whose exe path cannot be read are left out.
///
/// # Errors
///
/// Fails when the process list or this process's session cannot be read.
fn own_session_processes() -> Result<Vec<(u32, u32, PathBuf)>, ProcessError> {
    let own_session: u32 = ProcessEntry { pid: std::process::id(), parent_pid: 0 }.session_id()?;
    let mut processes: Vec<(u32, u32, PathBuf)> = Vec::new();
    for entry in ProcessEntry::list_all()? {
        if entry.session_id().ok() != Some(own_session) {
            continue;
        }
        let path: Result<PathBuf, ProcessError> = OpenedProcess::open(entry.pid, PROCESS_QUERY_LIMITED_INFORMATION)
            .and_then(|process: OpenedProcess| process.exe_path());
        if let Ok(path) = path {
            processes.push((entry.pid, entry.parent_pid, path));
        }
    }
    Ok(processes)
}

/// The memory the processes `pids` hold for themselves (private bytes), in bytes; processes that cannot be read count
/// as nothing.
fn private_bytes(pids: &[u32]) -> u64 {
    pids.iter()
        .filter_map(|&pid: &u32| OpenedProcess::open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok())
        .filter_map(|process: OpenedProcess| process.private_bytes().ok())
        .fold(0, u64::saturating_add)
}

/// How much of the computer's RAM is in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct MemoryUse {
    /// Physical memory in all, in bytes.
    pub(crate) total: u64,
    /// Physical memory in use, in bytes.
    pub(crate) used: u64,
}

impl MemoryUse {
    /// The memory use now.
    ///
    /// # Errors
    ///
    /// Fails when Windows cannot tell.
    pub(crate) fn now() -> Result<Self, ProcessError> {
        let mut status: MEMORYSTATUSEX = MEMORYSTATUSEX {
            dwLength: u32::try_from(size_of::<MEMORYSTATUSEX>()).map_err(|_| ProcessError::BadData("status size"))?,
            ..Default::default()
        };
        // SAFETY: `status` is a valid MEMORYSTATUSEX with its length set.
        unsafe { GlobalMemoryStatusEx(&raw mut status) }.map_err(ProcessError::win32("GlobalMemoryStatusEx"))?;
        Ok(Self { total: status.ullTotalPhys, used: status.ullTotalPhys.saturating_sub(status.ullAvailPhys) })
    }
}

/// Whether two Windows paths name the same file, ignoring letter case.
fn same_path(left: &Path, right: &Path) -> bool {
    left.as_os_str().eq_ignore_ascii_case(right.as_os_str())
        || left.to_string_lossy().to_lowercase() == right.to_string_lossy().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A browser's processes form one group whose root is the one started from outside.
    #[test]
    fn groups_a_browser_into_one_row_with_its_root() {
        let browser: PathBuf = PathBuf::from(r"C:\Apps\Browser\browser.exe");
        let processes: Vec<(u32, u32, PathBuf)> = vec![
            (20, 10, browser.clone()),
            (10, 1, PathBuf::from(r"C:\APPS\BROWSER\BROWSER.EXE")),
            (30, 10, browser.clone()),
            (40, 1, PathBuf::from(r"C:\Apps\Chat\chat.exe")),
        ];
        let groups: Vec<ExeGroup> = ExeGroup::group(&processes);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].root_pid, 10);
        assert_eq!(groups[0].pids, vec![20, 10, 30]);
        assert_eq!(groups[1].root_pid, 40);
    }

    /// The text after the `UNICODE_STRING` header is found through its pointer.
    #[test]
    fn reads_unicode_string_inside_buffer() {
        let text: Vec<u16> = "a b".encode_utf16().collect();
        let mut buffer: Vec<u64> = vec![0; 4];
        let text_address: u64 = (buffer.as_ptr() as u64) + 16;
        buffer[0] = 6; // Length 6 bytes, MaximumLength 0.
        buffer[1] = text_address;
        buffer[2] = u64::from(text[0]) | (u64::from(text[1]) << 16) | (u64::from(text[2]) << 32);
        assert_eq!(unicode_string_in(&buffer), Some(text.as_slice()));
    }

    /// A command line overwritten in place is cut at the NUL and its quote closed; a normal one is kept.
    #[test]
    fn repairs_overwritten_command_line() {
        assert_eq!(repair_command_line("\"C:\\a b\\gui.exe\0 "), "\"C:\\a b\\gui.exe\"");
        assert_eq!(repair_command_line("\"C:\\a.exe\" --x"), "\"C:\\a.exe\" --x");
    }

    /// A text pointer outside the buffer is refused, not followed.
    #[test]
    fn refuses_unicode_string_pointing_outside() {
        let mut buffer: Vec<u64> = vec![0; 4];
        buffer[0] = 6;
        buffer[1] = 0x1000;
        assert_eq!(unicode_string_in(&buffer), None);
    }

    /// This process is owned by a group of its own exe, not by one of another exe.
    #[test]
    fn a_held_process_is_checked_by_its_exe() {
        let own: OpenedProcess =
            OpenedProcess::open(std::process::id(), PROCESS_QUERY_LIMITED_INFORMATION).expect("own process");
        let exe: PathBuf = std::env::current_exe().expect("own exe");
        let group = |exe_path: PathBuf| -> ExeGroup {
            ExeGroup { exe_path, root_pid: std::process::id(), pids: vec![std::process::id()] }
        };
        assert!(group(exe.clone()).still_owns(std::process::id(), *own.handle));
        assert!(!group(exe.with_file_name("other.exe")).still_owns(std::process::id(), *own.handle));
    }

    /// Reads the launch of every app in this session and times the polling; run by hand:
    /// `cargo test live_snapshot -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the real processes of this PC"]
    fn live_snapshot() {
        use std::time::{Duration, Instant};

        // Timing: what Auto mode does every few seconds (the list), and the list plus every exe path.
        const ROUNDS: u32 = 50;
        let started: Instant = Instant::now();
        for _ in 0..ROUNDS {
            let _ = ProcessEntry::list_all().expect("snapshot");
        }
        let list_time: Duration = started.elapsed() / ROUNDS;
        let started: Instant = Instant::now();
        let mut opened: usize = 0;
        for _ in 0..ROUNDS {
            for entry in ProcessEntry::list_all().expect("snapshot") {
                if OpenedProcess::open(entry.pid, PROCESS_QUERY_LIMITED_INFORMATION)
                    .and_then(|process: OpenedProcess| process.exe_path())
                    .is_ok()
                {
                    opened += 1;
                }
            }
        }
        let paths_time: Duration = started.elapsed() / ROUNDS;
        let all: Vec<ProcessEntry> = ProcessEntry::list_all().expect("snapshot");
        println!(
            "{} processes; list only: {list_time:?}; list + every exe path: {paths_time:?} ({} paths read)\n",
            all.len(),
            opened / ROUNDS as usize
        );

        // The apps of this desktop session, one row per exe.
        let own_session: u32 =
            ProcessEntry { pid: std::process::id(), parent_pid: 0 }.session_id().expect("own session");
        let mut processes: Vec<(u32, u32, PathBuf)> = Vec::new();
        for entry in &all {
            if entry.session_id().ok() != Some(own_session) {
                continue;
            }
            let path: Result<PathBuf, ProcessError> = OpenedProcess::open(entry.pid, PROCESS_QUERY_LIMITED_INFORMATION)
                .and_then(|process: OpenedProcess| process.exe_path());
            match path {
                Ok(path) => processes.push((entry.pid, entry.parent_pid, path)),
                Err(error) => println!("[{}]: {error}", entry.pid),
            }
        }
        for group in ExeGroup::group(&processes) {
            println!("== {} ({} processes, root {})", group.exe_path.display(), group.pids.len(), group.root_pid);
            match LaunchInfo::read(group.root_pid) {
                Ok(info) => {
                    println!("   command line: {:?}", info.command_line.map_err(|e: ProcessError| e.to_string()));
                    println!("   directory:    {:?}", info.current_dir.map_err(|e: ProcessError| e.to_string()));
                    println!("   elevated:     {:?}", info.elevated.map_err(|e: ProcessError| e.to_string()));
                    println!("   AUMID:        {:?}", info.app_user_model_id.map_err(|e: ProcessError| e.to_string()));
                }
                Err(error) => println!("   not readable: {error}"),
            }
        }
    }
}
