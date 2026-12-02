//! The apps GameFocus knows: background apps it closes and games it watches.

use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::core::{HSTRING, PCWSTR};

use crate::system::autostart::AutostartEntry;
use crate::system::control::{Launch, StartError};
use crate::system::process::{ExeGroup, LaunchInfo, ProcessError};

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

    /// An app taken from its exe file (not running). For an Unreal Engine game's stub exe, the game's own exe is
    /// watched (the stub only starts it and exits, so the stub is never seen running) and the stub is what Play
    /// starts (as the user would; it may pass the game its settings).
    pub(crate) fn from_file(kind: AppKind, exe: &Path, autostart: &[AutostartEntry]) -> Self {
        let watched: PathBuf = unreal_game(exe).unwrap_or_else(|| exe.to_path_buf());
        Self { kind, name: display_name(&watched), launch: Launch::of_file(exe, autostart), exe_path: watched }
    }
}

/// The product name of an Unreal Engine game's stub exe (`<Game>.exe` in the game's root folder).
const UNREAL_STUB: &str = "BootstrapPackagedGame";

/// The game exe an Unreal Engine stub `exe` starts: the only `<folder>\Binaries\Win64\*-Win64-Shipping.exe` beside
/// it; `None` when `exe` is not a stub or the game exe is not found once.
fn unreal_game(exe: &Path) -> Option<PathBuf> {
    let [product] = version_strings(exe, ["ProductName"]);
    if product.as_deref() != Some(UNREAL_STUB) {
        return None;
    }
    let mut found: Vec<PathBuf> = Vec::new();
    for project in std::fs::read_dir(exe.parent()?).ok()?.flatten() {
        let Ok(binaries) = std::fs::read_dir(project.path().join(r"Binaries\Win64")) else { continue };
        found.extend(binaries.flatten().map(|file: std::fs::DirEntry| file.path()).filter(|path: &PathBuf| {
            path.file_name().is_some_and(|name: &std::ffi::OsStr| {
                name.to_string_lossy().to_lowercase().ends_with("-win64-shipping.exe")
            })
        }));
    }
    let [game] = <[PathBuf; 1]>::try_from(found).ok()?;
    log::info!("{} is an Unreal Engine stub: the game is {}", exe.display(), game.display());
    Some(game)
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

/// Version names that name no program: Unreal Engine's stub and default game names, the MFC template's text;
/// Windows' own exes are all "Microsoft Windows Operating System" (see [`is_placeholder`]).
const PLACEHOLDER_NAMES: [&str; 4] = [UNREAL_STUB, "UnrealGame", "UE4Game", "TODO:"];

/// The name of the exe `path` as users know it, cleaned of ®/™ marks, versions and bitness:
/// 1. the shorter of its product name and file description ("Rainmeter", not "Rainmeter desktop customization
///    tool"), unless they are a file name ("bg3.exe") or a placeholder;
/// 2. else the name of the installed program whose folder holds it: "Apps & features" entries (most installers, GOG),
///    Steam and Epic Games libraries ("Baldur's Gate 3");
/// 3. else its file name without `.exe`.
pub(crate) fn display_name(path: &Path) -> String {
    let stem: String = path
        .file_stem()
        .map_or_else(|| path.display().to_string(), |stem: &std::ffi::OsStr| stem.to_string_lossy().into_owned());
    let names: [Option<String>; 2] = version_strings(path, ["ProductName", "FileDescription"]);
    names
        .into_iter()
        .flatten()
        .filter(|name: &String| !is_placeholder(name))
        .map(|name: String| clean_name(&name))
        .filter(|name: &String| !name.is_empty())
        .min_by_key(|name: &String| name.chars().count())
        .or_else(|| installed_name(path, &installed_programs()))
        .unwrap_or(stem)
}

/// Whether the version name `name` names nothing: a file name (`bg3.exe`) or a placeholder.
fn is_placeholder(name: &str) -> bool {
    name.to_lowercase().ends_with(".exe")
        || name.contains("Operating System")
        || PLACEHOLDER_NAMES.iter().any(|placeholder: &&str| name.starts_with(placeholder))
}

/// `name` without ®/™/© marks, a version ("2.61.1", "version 1.18.2", "(5.1.1)", "- 11.0.61030") and bitness or
/// language at the end ("(64-bit)", "(x64)", "(x64 en-US)"); years and numbers that are part of a name stay
/// ("Photoshop 2020", "Forza Horizon 6").
fn clean_name(name: &str) -> String {
    let mut name: String = name.replace(['®', '™', '©'], "");
    for mark in ["(R)", "(TM)", "(C)", "(r)", "(tm)", "(c)"] {
        name = name.replace(mark, "");
    }
    let mut words: Vec<&str> = name.split_whitespace().collect();
    // Whether a version was just dropped: then the word before it ("version", "-") goes too.
    let mut after_version: bool = false;
    while let Some(&last) = words.last() {
        let version: bool = is_version(last.trim_matches(|c: char| c == '(' || c == ')'));
        let removable: bool = version
            || (after_version && ["-", "version", "v"].contains(&last.to_lowercase().as_str()))
            || (last.ends_with(')') && trailing_group_is_noise(&words));
        if !removable {
            break;
        }
        after_version = version;
        if last.ends_with(')') && !last.starts_with('(') {
            // A group of several words: drop up to the word opening it.
            let Some(open) = words.iter().rposition(|word: &&str| word.starts_with('(')) else { break };
            words.truncate(open);
        } else {
            words.pop();
        }
    }
    words.join(" ")
}

/// Whether `word` is a version: digits with at least one dot, maybe after a `v` ("1.18.2", "v2.0").
fn is_version(word: &str) -> bool {
    let digits: &str = word.strip_prefix(['v', 'V']).unwrap_or(word);
    digits.contains('.')
        && digits
            .split('.')
            .all(|part: &str| !part.is_empty() && part.chars().all(|c: char| c.is_ascii_digit()))
}

/// Whether the parenthesised group ending `words` tells only bitness, architecture or language ("(64-bit)",
/// "(x64 en-US)").
fn trailing_group_is_noise(words: &[&str]) -> bool {
    let Some(open) = words.iter().rposition(|word: &&str| word.starts_with('(')) else { return false };
    let group: String = words.get(open..).unwrap_or_default().join(" ").to_lowercase();
    ["bit", "x64", "x86", "arm64", "en-us"].iter().any(|noise: &&str| group.contains(noise))
}

/// The installed programs: (display name, install folder) from "Apps & features" and the Steam and Epic Games
/// libraries; folders that name no single program are left out ([`usable_programs`]).
fn installed_programs() -> Vec<(String, String)> {
    let mut programs: Vec<(String, String)> = Vec::new();
    for (root, path) in UNINSTALL_KEYS {
        let Ok(list) = root.open(path) else { continue };
        let Ok(names) = list.keys() else { continue };
        for name in names {
            let Ok(entry) = list.open(&name) else { continue };
            if let (Ok(display), Ok(folder)) = (entry.get_string("DisplayName"), entry.get_string("InstallLocation")) {
                programs.push((display, folder));
            }
        }
    }
    programs.extend(steam_games());
    programs.extend(epic_games());
    usable_programs(programs, &shared_folders())
}

/// Of `programs` (name, folder), those that can name an exe in their folder, names cleaned: a folder that is not
/// absolute, is shared by many programs (`shared`: Program Files, AppData, ... or a drive's root), or is claimed by
/// different programs ("Adobe Audition" and "Adobe Premiere Pro" both in `Program Files\Adobe`) names nothing.
/// Entries of one program and its add-ons ("Baldur's Gate 3", "Baldur's Gate 3 - Digital Deluxe Edition content")
/// keep the shortest name.
fn usable_programs(programs: Vec<(String, String)>, shared: &[String]) -> Vec<(String, String)> {
    let mut by_folder: Vec<(String, Vec<String>)> = Vec::new();
    for (name, folder) in programs {
        let name: String = clean_name(name.trim());
        let folder: String = folder.trim().trim_matches('"').trim_end_matches('\\').to_lowercase();
        let absolute: bool = folder.get(1..3) == Some(r":\") && !folder.contains(r"\..");
        if name.is_empty() || !absolute || shared.contains(&folder) {
            continue;
        }
        match by_folder.iter_mut().find(|(known, _): &&mut (String, Vec<String>)| *known == folder) {
            Some((_, names)) => names.push(name),
            None => by_folder.push((folder, vec![name])),
        }
    }
    by_folder
        .into_iter()
        .filter_map(|(folder, names): (String, Vec<String>)| {
            let shortest: &String = names.iter().min_by_key(|name: &&String| name.chars().count())?;
            let one_program: bool =
                names.iter().all(|name: &String| name.to_lowercase().starts_with(&shortest.to_lowercase()));
            one_program.then(|| (shortest.clone(), folder))
        })
        .collect()
}

/// The folders many programs live in (lowercase, no trailing `\`): Program Files, ProgramData, AppData, Windows.
fn shared_folders() -> Vec<String> {
    let mut folders: Vec<String> = Vec::new();
    for variable in
        ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData", "LOCALAPPDATA", "APPDATA", "SystemRoot"]
    {
        if let Ok(folder) = std::env::var(variable) {
            folders.push(folder.trim_end_matches('\\').to_lowercase());
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        folders.push(format!(r"{}\programs", local.trim_end_matches('\\').to_lowercase()));
    }
    let common: Vec<String> = folders
        .iter()
        .filter(|folder: &&String| folder.starts_with(r"c:\program files"))
        .map(|folder: &String| format!(r"{folder}\common files"))
        .collect();
    folders.extend(common);
    folders
}

/// The name of the installed program in `programs` whose folder holds the exe `path`: the deepest such folder.
fn installed_name(path: &Path, programs: &[(String, String)]) -> Option<String> {
    let exe: String = path.to_string_lossy().to_lowercase();
    programs
        .iter()
        .filter(|(_, folder): &&(String, String)| exe.starts_with(&format!("{folder}\\")))
        .max_by_key(|(_, folder): &&(String, String)| folder.len())
        .map(|(name, _): &(String, String)| name.clone())
}

/// The games of every Steam library: (name, folder) from `steamapps\appmanifest_*.acf`. Steam registers no
/// "Apps & features" entry when it was copied rather than installed.
fn steam_games() -> Vec<(String, String)> {
    let Ok(steam) = windows_registry::CURRENT_USER.open(r"Software\Valve\Steam") else { return Vec::new() };
    let Ok(steam_path) = steam.get_string("SteamPath") else { return Vec::new() };
    let steam_path: PathBuf = PathBuf::from(steam_path.replace('/', "\\"));
    let mut libraries: Vec<PathBuf> = vec![steam_path.clone()];
    if let Ok(folders) = std::fs::read_to_string(steam_path.join(r"steamapps\libraryfolders.vdf")) {
        libraries.extend(vdf_values(&folders, "path").into_iter().map(PathBuf::from));
    }
    libraries.dedup();
    let mut games: Vec<(String, String)> = Vec::new();
    for library in libraries {
        let Ok(files) = std::fs::read_dir(library.join("steamapps")) else { continue };
        for file in files.flatten() {
            let file_name: String = file.file_name().to_string_lossy().into_owned();
            if !(file_name.starts_with("appmanifest_") && file_name.ends_with(".acf")) {
                continue;
            }
            let Ok(manifest) = std::fs::read_to_string(file.path()) else { continue };
            if let (Some(name), Some(folder)) =
                (vdf_values(&manifest, "name").pop(), vdf_values(&manifest, "installdir").pop())
            {
                let folder: PathBuf = library.join(r"steamapps\common").join(folder);
                games.push((name, folder.to_string_lossy().into_owned()));
            }
        }
    }
    games
}

/// The values of the key `key` in Valve's text format (`"key"<tabs>"value"` lines), unescaped.
fn vdf_values(text: &str, key: &str) -> Vec<String> {
    let quoted: String = format!("\"{key}\"");
    text.lines()
        .filter_map(|line: &str| {
            let rest: &str = line.trim().strip_prefix(&quoted)?.trim();
            let value: &str = rest.strip_prefix('"')?.strip_suffix('"')?;
            Some(value.replace(r"\\", "\\"))
        })
        .collect()
}

/// The games installed by the Epic Games launcher: (name, folder) from its manifests (`*.item`, JSON).
fn epic_games() -> Vec<(String, String)> {
    let Ok(data) = std::env::var("ProgramData") else { return Vec::new() };
    let Ok(files) = std::fs::read_dir(Path::new(&data).join(r"Epic\EpicGamesLauncher\Data\Manifests")) else {
        return Vec::new();
    };
    files
        .flatten()
        .filter(|file: &std::fs::DirEntry| file.path().extension().is_some_and(|ext: &std::ffi::OsStr| ext == "item"))
        .filter_map(|file: std::fs::DirEntry| {
            let manifest: String = std::fs::read_to_string(file.path()).ok()?;
            Some((json_string(&manifest, "DisplayName")?, json_string(&manifest, "InstallLocation")?))
        })
        .collect()
}

/// The string value of the first key `key` in the JSON `text`, unescaped; `None` when missing or not a string.
fn json_string(text: &str, key: &str) -> Option<String> {
    let quoted: String = format!("\"{key}\"");
    let start: usize = text.find(&quoted)?.checked_add(quoted.len())?;
    let rest: &str = text.get(start..)?.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let mut value: String = String::new();
    let mut chars: std::str::Chars<'_> = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(value),
            '\\' => match chars.next()? {
                'n' => value.push('\n'),
                't' => value.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    value.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                other => value.push(other),
            },
            c => value.push(c),
        }
    }
    None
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

    /// File names and placeholders are not names; a name that is the file name with other case is ("Nextcloud").
    #[test]
    fn placeholders_are_not_names() {
        assert!(is_placeholder("bg3.exe"));
        assert!(is_placeholder("BootstrapPackagedGame"));
        assert!(is_placeholder("TODO: <File description>"));
        assert!(is_placeholder("Microsoft® Windows® Operating System"));
        assert!(!is_placeholder("Nextcloud"));
        assert!(!is_placeholder("Baldur's Gate 3"));
    }

    /// Marks, versions, bitness and language go; numbers that are part of the name stay.
    #[test]
    fn names_are_cleaned() {
        let cases: [(&str, &str); 12] = [
            ("HWiNFO® 64 (x64)", "HWiNFO 64"),
            ("PotPlayer 1.7.23172 (64-bit)", "PotPlayer"),
            ("KeePass Password Safe 2.61.1", "KeePass Password Safe"),
            ("LocalSend version 1.18.2", "LocalSend"),
            ("Waterfox (x64 en-US)", "Waterfox"),
            ("Gpg4win (5.1.1)", "Gpg4win"),
            (
                "Microsoft Visual C++ 2012 Redistributable (x86) - 11.0.61030",
                "Microsoft Visual C++ 2012 Redistributable",
            ),
            ("Microsoft (R) Contacts Import Tool", "Microsoft Contacts Import Tool"),
            ("Halo Infinite™", "Halo Infinite"),
            ("Forza Horizon 6", "Forza Horizon 6"),
            ("Adobe Photoshop 2020", "Adobe Photoshop 2020"),
            ("Hardware Info Program for x64 (HWiNFO® 64)", "Hardware Info Program for x64 (HWiNFO 64)"),
        ];
        for (name, cleaned) in cases {
            assert_eq!(clean_name(name), cleaned, "{name}");
        }
    }

    /// The installed program whose folder holds the exe names it: the deepest folder, the shortest of a program's
    /// names; folders of many programs or of different programs name nothing.
    #[test]
    fn installed_programs_name_their_exes() {
        let entries: Vec<(String, String)> = [
            ("Baldur's Gate 3 - Digital Deluxe Edition content", r"D:\Games\Baldurs Gate 3\"),
            ("Baldur's Gate 3", r"D:\Games\Baldurs Gate 3\"),
            ("Games", r"D:\Games"),
            ("Other", r"D:\Games\Baldurs Gate"),
            ("Adobe Audition 2020", r"C:\Program Files\Adobe"),
            ("Adobe Premiere Pro 2020", r"C:\Program Files\Adobe"),
            ("Everything", r"C:\Program Files"),
            ("Root", r"E:\"),
            ("Relative", r"C:\Program Files\Gpg4win\..\GnuPG"),
            ("HWiNFO 8.54.6090", r#""C:\Tools\HWiNFO""#),
        ]
        .map(|(name, folder): (&str, &str)| (String::from(name), String::from(folder)))
        .to_vec();
        let programs: Vec<(String, String)> = usable_programs(entries, &[String::from(r"c:\program files")]);
        let name = |exe: &str| installed_name(Path::new(exe), &programs);
        assert_eq!(name(r"D:\Games\Baldurs Gate 3\bin\bg3.exe"), Some(String::from("Baldur's Gate 3")));
        assert_eq!(name(r"D:\Games\Other\x.exe"), Some(String::from("Games")));
        assert_eq!(name(r"C:\Program Files\Adobe\Lightroom\lightroom.exe"), None);
        assert_eq!(name(r"C:\Program Files\Tool\tool.exe"), None);
        assert_eq!(name(r"E:\x.exe"), None);
        assert_eq!(name(r"C:\Program Files\GnuPG\gpg.exe"), None);
        assert_eq!(name(r"C:\Tools\HWiNFO\HWiNFO.exe"), Some(String::from("HWiNFO")));
    }

    /// Valve's and JSON's string values are read and unescaped.
    #[test]
    fn manifests_are_read() {
        let vdf: &str = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Games\\\\Steam\"\n\t}\n}";
        assert_eq!(vdf_values(vdf, "path"), vec![String::from(r"D:\Games\Steam")]);
        let json: &str =
            "{\n\t\"DisplayName\": \"Alan Wake 2 \\u00e9\",\n\t\"InstallLocation\": \"E:\\\\Epic\\\\AW2\"\n}";
        assert_eq!(json_string(json, "DisplayName"), Some(String::from("Alan Wake 2 é")));
        assert_eq!(json_string(json, "InstallLocation"), Some(String::from(r"E:\Epic\AW2")));
        assert_eq!(json_string(json, "Missing"), None);
    }

    /// An Unreal Engine stub is replaced with the game exe it starts.
    #[test]
    #[ignore = "reads S.T.A.L.K.E.R. 2 on this PC"]
    fn live_unreal_stub() {
        assert_eq!(
            unreal_game(Path::new(r"D:\Games\STALKER2\Stalker2.exe")),
            Some(PathBuf::from(r"D:\Games\STALKER2\Stalker2\Binaries\Win64\Stalker2-Win64-Shipping.exe"))
        );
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

    /// Prints the version names, the installed program's name and the name chosen for every exe under the folders
    /// `GAMEFOCUS_ROOTS` (`;`-separated, default `D:\Games`).
    #[test]
    #[ignore = "reads this PC's files"]
    fn live_names() {
        let roots: String = std::env::var("GAMEFOCUS_ROOTS").unwrap_or_else(|_| String::from(r"D:\Games"));
        let programs: Vec<(String, String)> = installed_programs();
        let mut folders: Vec<PathBuf> = roots.split(';').map(PathBuf::from).collect();
        while let Some(folder) = folders.pop() {
            let Ok(entries) = std::fs::read_dir(&folder) else { continue };
            for entry in entries.flatten() {
                let path: PathBuf = entry.path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|ext: &std::ffi::OsStr| ext.eq_ignore_ascii_case("exe")) {
                    let [product, description] = version_strings(&path, ["ProductName", "FileDescription"]);
                    let installed: Option<String> = installed_name(&path, &programs);
                    println!(
                        "{} | product {product:?} | description {description:?} | installed {installed:?} | => {}",
                        path.display(),
                        display_name(&path)
                    );
                }
            }
        }
    }
}
