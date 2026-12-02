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

/// The registry keys listing installed programs ("Apps & features"), with their names and folders.
const UNINSTALL_KEYS: [(&windows_registry::Key, &str); 3] = [
    (windows_registry::LOCAL_MACHINE, r"Software\Microsoft\Windows\CurrentVersion\Uninstall"),
    (windows_registry::LOCAL_MACHINE, r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
    (windows_registry::CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Uninstall"),
];

/// The name of the exe `path` as users know it:
/// 1. the shorter of its product name and file description ("Rainmeter", not "Rainmeter desktop customization
///    tool"), unless they are only its file name ("bg3.exe");
/// 2. else the name of the installed program whose folder holds it (Steam, GOG and most installers register one:
///    "Baldur's Gate 3");
/// 3. else its file name without `.exe`.
pub(crate) fn display_name(path: &Path) -> String {
    let stem: String = path
        .file_stem()
        .map_or_else(|| path.display().to_string(), |stem: &std::ffi::OsStr| stem.to_string_lossy().into_owned());
    let names: [Option<String>; 2] = version_strings(path, ["ProductName", "FileDescription"]);
    names
        .into_iter()
        .flatten()
        .filter(|name: &String| !is_file_name(name, &stem))
        .min_by_key(|name: &String| name.chars().count())
        .or_else(|| installed_name(path, &installed_programs()))
        .unwrap_or(stem)
}

/// Whether `name` is just a file name (ends with `.exe`, or is the exe's file name `stem`), not a real name.
fn is_file_name(name: &str, stem: &str) -> bool {
    let name: String = name.to_lowercase();
    name.ends_with(".exe") || name == stem.to_lowercase()
}

/// The installed programs: (display name, install folder) of every entry that has both.
fn installed_programs() -> Vec<(String, String)> {
    let mut programs: Vec<(String, String)> = Vec::new();
    for (root, path) in UNINSTALL_KEYS {
        let Ok(list) = root.open(path) else { continue };
        let Ok(names) = list.keys() else { continue };
        for name in names {
            let Ok(entry) = list.open(&name) else { continue };
            let (Ok(display), Ok(folder)) = (entry.get_string("DisplayName"), entry.get_string("InstallLocation"))
            else {
                continue;
            };
            if !display.trim().is_empty() && !folder.trim().is_empty() {
                programs.push((display.trim().to_owned(), folder.trim().trim_matches('"').to_owned()));
            }
        }
    }
    programs
}

/// The name of the installed program in `programs` whose folder holds the exe `path`: the deepest such folder, and
/// of the entries for it (a game and its DLCs share a folder) the shortest name.
fn installed_name(path: &Path, programs: &[(String, String)]) -> Option<String> {
    let exe: String = path.to_string_lossy().to_lowercase();
    programs
        .iter()
        .filter_map(|(name, folder): &(String, String)| {
            let folder: String = format!("{}\\", folder.to_lowercase().trim_end_matches('\\'));
            exe.starts_with(&folder).then_some((folder.len(), name))
        })
        .min_by_key(|(depth, name): &(usize, &String)| (std::cmp::Reverse(*depth), name.chars().count()))
        .map(|(_, name): (usize, &String)| name.clone())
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

/// The string `key` of the version information `data`, from the first string table that has it; `None` when missing
/// or empty.
fn version_string(data: &[u8], key: &str) -> Option<String> {
    let declared: Vec<(u16, u16)> = query_value(data, r"\VarFileInfo\Translation")
        .map(|translation: &[u8]| {
            translation
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&[l0, l1, c0, c1]: &[u8; 4]| (u16::from_le_bytes([l0, l1]), u16::from_le_bytes([c0, c1])))
                .collect()
        })
        .unwrap_or_default();
    string_tables(&declared).into_iter().find_map(|table: String| {
        let text: &[u8] = query_value(data, &format!(r"\StringFileInfo\{table}\{key}"))?;
        let units: Vec<u16> = text.as_chunks::<2>().0.iter().map(|pair: &[u8; 2]| u16::from_le_bytes(*pair)).collect();
        let end: usize = units.iter().position(|&unit: &u16| unit == 0).unwrap_or(units.len());
        let value: String = String::from_utf16_lossy(units.get(..end)?).trim().to_owned();
        (!value.is_empty()).then_some(value)
    })
}

/// The string tables (`llllcccc`: language, code page) to look in, in order: those the file declares, then the same
/// code pages in US English, then the common ones. Files often declare a table their strings are not in (Forza
/// Horizon 6 declares `000004e4` and keeps them in `040904e4`).
fn string_tables(declared: &[(u16, u16)]) -> Vec<String> {
    /// US English.
    const ENGLISH: u16 = 0x0409;
    /// The code pages tables use: Unicode and Western.
    const COMMON: [(u16, u16); 4] = [(ENGLISH, 0x04B0), (ENGLISH, 0x04E4), (0, 0x04B0), (0, 0x04E4)];
    let mut tables: Vec<String> = Vec::new();
    let pairs = declared
        .iter()
        .copied()
        .chain(declared.iter().map(|&(_, code_page): &(u16, u16)| (ENGLISH, code_page)))
        .chain(COMMON);
    for (language, code_page) in pairs {
        let table: String = format!("{language:04x}{code_page:04x}");
        if !tables.contains(&table) {
            tables.push(table);
        }
    }
    tables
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

    /// A version name that is only the file name is not taken.
    #[test]
    fn file_names_are_not_names() {
        assert!(is_file_name("bg3.exe", "bg3"));
        assert!(is_file_name("BG3", "bg3"));
        assert!(!is_file_name("Baldur's Gate 3", "bg3"));
    }

    /// The installed program whose folder holds the exe names it: the deepest folder, then the shortest name.
    #[test]
    fn installed_programs_name_their_exes() {
        let programs: Vec<(String, String)> = vec![
            (
                String::from("Baldur's Gate 3 - Digital Deluxe Edition content"),
                String::from(r"D:\Games\Baldurs Gate 3\"),
            ),
            (String::from("Baldur's Gate 3"), String::from(r"D:\Games\Baldurs Gate 3\")),
            (String::from("Games"), String::from(r"D:\Games")),
            (String::from("Other"), String::from(r"D:\Games\Baldurs Gate")),
        ];
        let exe: &Path = Path::new(r"D:\Games\Baldurs Gate 3\bin\bg3.exe");
        assert_eq!(installed_name(exe, &programs), Some(String::from("Baldur's Gate 3")));
        assert_eq!(installed_name(Path::new(r"C:\Tools\x.exe"), &programs), None);
    }

    /// The declared tables come first, then the same code pages in English, then the common ones, without repeats.
    #[test]
    fn string_tables_try_the_declared_then_the_common() {
        let tables: Vec<String> = string_tables(&[(0, 0x04E4)]);
        assert_eq!(tables, vec!["000004e4", "040904e4", "040904b0", "000004b0"]);
    }

    /// A Windows exe has a file description; a missing file falls back to its file name.
    #[test]
    fn names_come_from_the_version_information() {
        assert_eq!(display_name(Path::new(r"C:\Windows\System32\charmap.exe")), "Character Map");
        assert_eq!(display_name(Path::new(r"C:\Nowhere\Some Tool.exe")), "Some Tool");
    }
}
