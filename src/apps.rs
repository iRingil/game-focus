//! The apps GameFocus knows: background apps it closes and games it watches.

use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::core::{HSTRING, PCWSTR};

use crate::autostart::AutostartEntry;
use crate::control::{Launch, StartError};
use crate::process::{ExeGroup, LaunchInfo, ProcessError};

/// Which list an app belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AppKind {
    /// A background app: closed while a game runs.
    Background,
    /// A game: watched for; its running closes the background apps.
    Game,
}

impl AppKind {
    /// The name stored in the database.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Background => "background",
            Self::Game => "game",
        }
    }

    /// The kind stored as `key`, if it is one.
    pub(crate) fn from_key(key: &str) -> Option<Self> {
        match key {
            "background" => Some(Self::Background),
            "game" => Some(Self::Game),
            _ => None,
        }
    }
}

/// Database id of an app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct AppId(pub(crate) i64);

/// An app in one of the lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct App {
    /// Its database id.
    pub(crate) id: AppId,
    /// Which list it is in.
    pub(crate) kind: AppKind,
    /// The name shown: the exe's file description, or its file name.
    pub(crate) name: String,
    /// Full path of its exe; running processes are matched to it as the same file.
    pub(crate) exe_path: PathBuf,
    /// How it is started when there is no fresher launch (captured when it was added).
    pub(crate) launch: Launch,
}

/// An app about to be added: an [`App`] without its id yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NewApp {
    /// Which list it goes into.
    pub(crate) kind: AppKind,
    /// The name shown.
    pub(crate) name: String,
    /// Full path of its exe.
    pub(crate) exe_path: PathBuf,
    /// How it is started.
    pub(crate) launch: Launch,
}

impl NewApp {
    /// An app taken from the running processes `group`, its launch read from the process started first.
    ///
    /// # Errors
    ///
    /// Fails when the process is gone or its launch cannot be read.
    pub(crate) fn from_running(
        kind: AppKind,
        group: &ExeGroup,
        autostart: &[AutostartEntry],
    ) -> Result<Self, CaptureError> {
        let info: LaunchInfo = LaunchInfo::read(group.root_pid)?;
        let launch: Launch = Launch::choose(&info, autostart)?;
        Ok(Self { kind, name: display_name(&group.exe_path), exe_path: group.exe_path.clone(), launch })
    }

    /// An app taken from its exe file (not running).
    pub(crate) fn from_file(kind: AppKind, exe: &Path, autostart: &[AutostartEntry]) -> Self {
        Self { kind, name: display_name(exe), exe_path: exe.to_path_buf(), launch: Launch::of_file(exe, autostart) }
    }
}

/// A failure to read how a running app was started.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CaptureError {
    /// The process could not be read.
    #[error(transparent)]
    Process(#[from] ProcessError),
    /// No launch could be made of what was read.
    #[error(transparent)]
    Launch(#[from] StartError),
}

/// The name of the exe `path` as users know it: the shorter of its product name and file description ("Rainmeter",
/// not "Rainmeter desktop customization tool"), else its file name without `.exe`.
pub(crate) fn display_name(path: &Path) -> String {
    let names: [Option<String>; 2] = version_strings(path, ["ProductName", "FileDescription"]);
    names.into_iter().flatten().min_by_key(|name: &String| name.chars().count()).unwrap_or_else(|| {
        path.file_stem()
            .map_or_else(|| path.display().to_string(), |stem: &std::ffi::OsStr| stem.to_string_lossy().into_owned())
    })
}

/// The values `keys` of the exe's version information, in its first language; `None` for a missing or empty one.
fn version_strings<const N: usize>(path: &Path, keys: [&str; N]) -> [Option<String>; N] {
    let Some(data) = version_info(path) else { return std::array::from_fn(|_| None) };
    keys.map(|key: &str| version_string(&data, key))
}

/// The version information block of the exe `path`, if it has one.
fn version_info(path: &Path) -> Option<Vec<u8>> {
    let file: HSTRING = HSTRING::from(path.as_os_str());
    // SAFETY: a NUL-terminated path; the handle out-parameter is optional.
    let size: u32 = unsafe { GetFileVersionInfoSizeW(&file, None) };
    if size == 0 {
        return None;
    }
    let mut data: Vec<u8> = vec![0; size as usize];
    // SAFETY: `data` holds `size` bytes.
    unsafe { GetFileVersionInfoW(&file, None, size, data.as_mut_ptr().cast()) }.ok()?;
    Some(data)
}

/// The string `key` of the version information `data`, in its first language; `None` when missing or empty.
fn version_string(data: &[u8], key: &str) -> Option<String> {
    // 1. The first language and code page of the string tables.
    let translation: &[u8] = query_value(data, r"\VarFileInfo\Translation")?;
    let [l0, l1, c0, c1, ..] = *translation else { return None };
    let (language, code_page): (u16, u16) = (u16::from_le_bytes([l0, l1]), u16::from_le_bytes([c0, c1]));
    // 2. The string in that table.
    let text: &[u8] = query_value(data, &format!(r"\StringFileInfo\{language:04x}{code_page:04x}\{key}"))?;
    let units: Vec<u16> = text.as_chunks::<2>().0.iter().map(|pair: &[u8; 2]| u16::from_le_bytes(*pair)).collect();
    let end: usize = units.iter().position(|&unit: &u16| unit == 0).unwrap_or(units.len());
    let description: String = String::from_utf16_lossy(units.get(..end)?).trim().to_owned();
    (!description.is_empty()).then_some(description)
}

/// The bytes of the value `name` in the version information `data` (a string value: UTF-16 units, NUL included).
fn query_value<'a>(data: &'a [u8], name: &str) -> Option<&'a [u8]> {
    let name: HSTRING = HSTRING::from(name);
    let mut pointer: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut length: u32 = 0;
    // SAFETY: `data` is the block GetFileVersionInfoW filled; the out pointers are valid.
    let found: bool =
        unsafe { VerQueryValueW(data.as_ptr().cast(), PCWSTR(name.as_ptr()), &raw mut pointer, &raw mut length) }
            .as_bool();
    if !found || pointer.is_null() {
        return None;
    }
    // The value lies inside `data`; a string's length is counted in UTF-16 units, the translation's in bytes.
    let start: usize = (pointer as usize).checked_sub(data.as_ptr() as usize)?;
    let bytes: usize = if name.to_string().starts_with(r"\StringFileInfo") {
        (length as usize).checked_mul(2)?
    } else {
        length as usize
    };
    data.get(start..start.checked_add(bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stored kind names read back as the same kinds.
    #[test]
    fn kinds_round_trip() {
        for kind in [AppKind::Background, AppKind::Game] {
            assert_eq!(AppKind::from_key(kind.key()), Some(kind));
        }
        assert_eq!(AppKind::from_key("other"), None);
    }

    /// A Windows exe has a file description; a missing file falls back to its file name.
    #[test]
    fn names_come_from_the_version_information() {
        assert_eq!(display_name(Path::new(r"C:\Windows\System32\charmap.exe")), "Character Map");
        assert_eq!(display_name(Path::new(r"C:\Nowhere\Some Tool.exe")), "Some Tool");
    }
}
