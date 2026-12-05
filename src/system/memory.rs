//! Freeing RAM for a game: the working sets of the other processes are emptied (their pages leave RAM for the standby
//! list or, once written, the page file) and the system file cache is flushed.

use windows::Win32::Foundation::{ERROR_NOT_ALL_ASSIGNED, GetLastError, HANDLE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_INCREASE_QUOTA_NAME, SE_PRIVILEGE_ENABLED,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
};
use windows::Win32::System::Memory::SetSystemFileCacheSize;
use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
};
use windows::core::Owned;

use crate::i18n::{Language, Text};
use crate::system::process::{ProcessEntry, ProcessError};

/// The size `SetSystemFileCacheSize` takes, as both limits, to flush the file cache.
const FLUSH_FILE_CACHE: usize = usize::MAX;

/// A failure while freeing memory.
#[derive(Debug, thiserror::Error)]
pub(crate) enum MemoryError {
    /// The process list could not be read.
    #[error(transparent)]
    Processes(#[from] ProcessError),
    /// A Win32 call failed.
    #[error("{call} failed: {source}")]
    Win32 {
        /// The function that failed.
        call: &'static str,
        /// The error Windows returned.
        #[source]
        source: windows::core::Error,
    },
    /// GameFocus's token does not hold the privilege the call needs.
    #[error("the privilege to change the file cache is not held")]
    PrivilegeNotHeld,
}

impl MemoryError {
    /// Why it failed, for the user in `language`: Windows' own text (in the language of Windows), or GameFocus's.
    pub(crate) fn reason(&self, language: Language) -> String {
        match self {
            Self::Processes(error) => error.reason(),
            Self::Win32 { source, .. } => source.to_string(),
            Self::PrivilegeNotHeld => language.text(Text::ReasonPrivilegeNotHeld).to_owned(),
        }
    }
}

/// What emptying the working sets did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Emptied {
    /// Processes whose working set was emptied.
    pub(crate) processes: usize,
    /// Processes that could not be opened or emptied (protected ones, or gone meanwhile).
    pub(crate) refused: usize,
}

/// Empties the working set of every process except those in `spared` and GameFocus itself.
///
/// # Errors
///
/// Fails when the process list cannot be read.
pub(crate) fn empty_working_sets(spared: &[u32]) -> Result<Emptied, MemoryError> {
    let own: u32 = std::process::id();
    let mut emptied: Emptied = Emptied::default();
    for entry in ProcessEntry::list_all()? {
        if entry.pid == own || spared.contains(&entry.pid) {
            continue;
        }
        if empty_working_set(entry.pid) {
            emptied.processes = emptied.processes.saturating_add(1);
        } else {
            emptied.refused = emptied.refused.saturating_add(1);
        }
    }
    Ok(emptied)
}

/// Empties the working set of the process `pid`; returns whether it was done.
fn empty_working_set(pid: u32) -> bool {
    // SAFETY: plain call; the returned handle is owned by `Owned` and closed on drop.
    let opened: windows::core::Result<HANDLE> =
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, false, pid) };
    let Ok(handle) = opened else { return false };
    // SAFETY: `handle` was just opened and is owned here.
    let handle: Owned<HANDLE> = unsafe { Owned::new(handle) };
    // SAFETY: `handle` is open with PROCESS_SET_QUOTA, as the call needs.
    unsafe { EmptyWorkingSet(*handle) }.is_ok()
}

/// Flushes the system file cache (its pages leave RAM for the standby list).
///
/// # Errors
///
/// Fails when the privilege the call needs cannot be enabled, or Windows refuses.
pub(crate) fn flush_file_cache() -> Result<(), MemoryError> {
    enable_increase_quota()?;
    // SAFETY: plain call with values; both limits at their largest flush the cache.
    unsafe { SetSystemFileCacheSize(FLUSH_FILE_CACHE, FLUSH_FILE_CACHE, 0) }
        .map_err(|source: windows::core::Error| MemoryError::Win32 { call: "SetSystemFileCacheSize", source })
}

/// Enables the privilege to change the file cache (`SeIncreaseQuotaPrivilege`) in GameFocus's token.
///
/// # Errors
///
/// Fails when the token cannot be opened or changed, or does not hold the privilege.
fn enable_increase_quota() -> Result<(), MemoryError> {
    let win32 = |call: &'static str| move |source: windows::core::Error| MemoryError::Win32 { call, source };
    let mut token: HANDLE = HANDLE::default();
    // SAFETY: the pseudo handle of this process needs no closing; `token` is a valid out pointer.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &raw mut token) }
        .map_err(win32("OpenProcessToken"))?;
    // SAFETY: `token` was just opened and is owned here.
    let token: Owned<HANDLE> = unsafe { Owned::new(token) };
    let mut luid: LUID = LUID::default();
    // SAFETY: the name is a static wide string; `luid` is a valid out pointer.
    unsafe { LookupPrivilegeValueW(None, SE_INCREASE_QUOTA_NAME, &raw mut luid) }
        .map_err(win32("LookupPrivilegeValueW"))?;
    let privileges: TOKEN_PRIVILEGES = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }],
    };
    // SAFETY: `token` is open with TOKEN_ADJUST_PRIVILEGES; `privileges` is a valid TOKEN_PRIVILEGES with one entry.
    unsafe { AdjustTokenPrivileges(*token, false, Some(&raw const privileges), 0, None, None) }
        .map_err(win32("AdjustTokenPrivileges"))?;
    // The call succeeds even when the token lacks the privilege; then the last error tells.
    // SAFETY: plain call reading this thread's last error.
    if unsafe { GetLastError() } == ERROR_NOT_ALL_ASSIGNED {
        return Err(MemoryError::PrivilegeNotHeld);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live check: empties the working sets of all processes but this one and flushes the file cache, then prints how
    /// many processes were emptied and refused, and how much memory is in use before and after.
    #[test]
    #[ignore = "empties the working sets of the processes on this computer"]
    fn live_free_memory() {
        let before: crate::system::process::MemoryUse =
            crate::system::process::MemoryUse::now().expect("memory use before");
        let emptied: Emptied = empty_working_sets(&[]).expect("working sets emptied");
        let flushed: Result<(), MemoryError> = flush_file_cache();
        let after: crate::system::process::MemoryUse =
            crate::system::process::MemoryUse::now().expect("memory use after");
        let megabyte: u64 = 1024 * 1024;
        println!(
            "emptied {} processes, refused {}; file cache flushed: {flushed:?}; in use {} MB -> {} MB",
            emptied.processes,
            emptied.refused,
            before.used / megabyte,
            after.used / megabyte
        );
        flushed.expect("file cache flushed");
    }
}
