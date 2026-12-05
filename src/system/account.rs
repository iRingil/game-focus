//! Windows accounts: the one GameFocus runs as, and the one signed in to its session.
//!
//! They differ when the UAC prompt was answered with another administrator's password: GameFocus then works with that
//! account's rights, settings and sign-in task, not the player's.

use std::fmt;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::{
    GetTokenInformation, LookupAccountSidW, SID_NAME_USE, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTS_INFO_CLASS, WTSDomainName, WTSFreeMemory,
    WTSQuerySessionInformationW, WTSUserName,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{Owned, PWSTR};

use crate::system::wide;

/// Room for an account's name or domain, in UTF-16 units (user names have at most 256, domains fewer).
const NAME_UNITS: usize = 257;

/// A Windows account: its domain (the computer's name for a local account) and user name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Account {
    /// Domain, or the computer's name.
    domain: String,
    /// User name.
    name: String,
}

impl Account {
    /// Whether `other` is the same account (Windows ignores case in account names).
    pub(crate) fn same(&self, other: &Self) -> bool {
        self.domain.to_lowercase() == other.domain.to_lowercase()
            && self.name.to_lowercase() == other.name.to_lowercase()
    }
}

impl fmt::Display for Account {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, r"{}\{}", self.domain, self.name)
    }
}

/// The account GameFocus runs as: the user of its process token.
///
/// # Errors
///
/// Fails when the token cannot be read or its user has no name.
pub(crate) fn own() -> windows::core::Result<Account> {
    let mut token: HANDLE = HANDLE::default();
    // SAFETY: the pseudo handle of this process needs no closing; `token` is a valid out pointer, owned right after.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) }?;
    // SAFETY: the token was just opened and is owned only here.
    let token: Owned<HANDLE> = unsafe { Owned::new(token) };
    let mut size: u32 = 0;
    // SAFETY: no buffer: the call only writes the size it needs to `size`; its "buffer too small" error is expected.
    let _ = unsafe { GetTokenInformation(*token, TokenUser, None, 0, &raw mut size) };
    // `u64` units keep the buffer aligned for `TOKEN_USER` (pointer-aligned).
    let units: usize = usize::try_from(size).map_err(|_| windows::core::Error::empty())?.div_ceil(size_of::<u64>());
    let mut buffer: Vec<u64> = vec![0; units.max(size_of::<TOKEN_USER>().div_ceil(size_of::<u64>()))];
    // SAFETY: `buffer` has at least `size` bytes; `size` is a valid out pointer.
    unsafe { GetTokenInformation(*token, TokenUser, Some(buffer.as_mut_ptr().cast()), size, &raw mut size) }?;
    // SAFETY: the call wrote a `TOKEN_USER` at the buffer's start, which is aligned and large enough for it; its SID
    // points into the same buffer, which lives until the end of this function.
    let user: &TOKEN_USER = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
    let mut name: [u16; NAME_UNITS] = [0; NAME_UNITS];
    let mut domain: [u16; NAME_UNITS] = [0; NAME_UNITS];
    let mut name_units: u32 = u32::try_from(NAME_UNITS).map_err(|_| windows::core::Error::empty())?;
    let mut domain_units: u32 = name_units;
    let mut kind: SID_NAME_USE = SID_NAME_USE::default();
    // SAFETY: the SID is valid (see above); the buffers hold the unit counts passed with them; all out pointers are
    // valid.
    unsafe {
        LookupAccountSidW(
            None,
            user.User.Sid,
            Some(PWSTR(name.as_mut_ptr())),
            &raw mut name_units,
            Some(PWSTR(domain.as_mut_ptr())),
            &raw mut domain_units,
            &raw mut kind,
        )
    }?;
    Ok(Account { domain: wide::text_until_nul(&domain), name: wide::text_until_nul(&name) })
}

/// The account signed in to GameFocus's session, `None` when no one is (or Windows doesn't say).
///
/// # Errors
///
/// Fails when Windows refuses to tell the session's user.
pub(crate) fn signed_in() -> windows::core::Result<Option<Account>> {
    let name: String = session_text(WTSUserName)?;
    if name.is_empty() {
        return Ok(None);
    }
    Ok(Some(Account { domain: session_text(WTSDomainName)?, name }))
}

/// The text `class` of this process's session.
///
/// # Errors
///
/// Fails when Windows refuses the query.
fn session_text(class: WTS_INFO_CLASS) -> windows::core::Result<String> {
    let mut text: PWSTR = PWSTR::null();
    let mut bytes: u32 = 0;
    // SAFETY: plain query of this process's own session; the out pointers are valid; the buffer is freed below.
    unsafe {
        WTSQuerySessionInformationW(
            Some(WTS_CURRENT_SERVER_HANDLE),
            WTS_CURRENT_SESSION,
            class,
            &raw mut text,
            &raw mut bytes,
        )
    }?;
    if text.is_null() {
        return Ok(String::new());
    }
    // SAFETY: Windows returned a NUL-terminated string, valid until it is freed right after.
    let value: String = unsafe { text.to_string() }.unwrap_or_default();
    // SAFETY: the buffer came from `WTSQuerySessionInformationW` and is freed once.
    unsafe { WTSFreeMemory(text.as_ptr().cast()) };
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The account named `domain\name`.
    fn account(domain: &str, name: &str) -> Account {
        Account { domain: domain.to_owned(), name: name.to_owned() }
    }

    /// Accounts match whatever the case of their names, Cyrillic ones too.
    #[test]
    fn names_match_ignoring_case() {
        assert!(account("PREDATOR", "Ringil").same(&account("predator", "RINGIL")));
        assert!(account("ПК", "Игрок").same(&account("пк", "ИГРОК")));
        assert!(!account("PREDATOR", "Ringil").same(&account("PREDATOR", "Admin")));
        assert_eq!(account("PREDATOR", "Ringil").to_string(), r"PREDATOR\Ringil");
    }

    /// GameFocus run by hand from the signed-in user's shell runs as that user.
    #[test]
    #[ignore = "reads this computer's accounts"]
    fn live_own_is_signed_in() {
        let own: Account = own().expect("own account");
        let signed_in: Account = signed_in().expect("session").expect("someone signed in");
        log::info!("own {own}, signed in {signed_in}");
        assert!(own.same(&signed_in), "{own} vs {signed_in}");
    }
}
