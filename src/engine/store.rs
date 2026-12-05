//! Settings and state in SQLite (`%LOCALAPPDATA%\GameFocus\GameFocus.sqlite`): the two lists, the settings, and the
//! apps closed now with how to start them again.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::APP_NAME;
use crate::engine::apps::{App, AppId, AppKind, NewApp};
use crate::engine::watcher::Mode;
use crate::i18n::Language;
use crate::system::control::{Launch, LaunchOrigin};
use crate::ui::theme::ThemeChoice;

/// Default restore delay.
pub(crate) const DEFAULT_RESTORE_DELAY: Duration = Duration::from_secs(15);

/// Longest restore delay accepted, in seconds.
pub(crate) const MAX_RESTORE_DELAY_SECONDS: u64 = 600;

/// How long a write waits for the other connection's write to finish.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// The tables; created when missing.
const SCHEMA: &str = "
    PRAGMA journal_mode = WAL;
    PRAGMA foreign_keys = ON;
    CREATE TABLE IF NOT EXISTS apps (
        id INTEGER PRIMARY KEY,
        kind TEXT NOT NULL,
        name TEXT NOT NULL,
        exe_path TEXT NOT NULL,
        program TEXT NOT NULL,
        arguments TEXT NOT NULL,
        directory TEXT,
        origin TEXT NOT NULL,
        elevated INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS closed (
        app_id INTEGER PRIMARY KEY REFERENCES apps(id) ON DELETE CASCADE,
        program TEXT NOT NULL,
        arguments TEXT NOT NULL,
        directory TEXT,
        origin TEXT NOT NULL,
        elevated INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS settings (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
";

/// A value kept in the database by a fixed name: the mode, the language, which list an app is in, ...
pub(crate) trait StoredName: Copy + PartialEq + 'static {
    /// Every value, in the order offered.
    const ALL: &'static [Self];

    /// The name the value is stored as.
    fn key(self) -> &'static str;

    /// The value stored as `key`, if it is one.
    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|value: &Self| value.key() == key)
    }
}

/// A failure of the settings database.
#[derive(Debug, thiserror::Error)]
pub(crate) enum StoreError {
    /// SQLite refused.
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    /// The data folder cannot be found or made.
    #[error("the data folder: {0}")]
    Folder(#[from] std::io::Error),
}

/// What the window's close button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum CloseAction {
    /// Hides the window to the tray; GameFocus keeps working.
    #[default]
    HideToTray,
    /// Quits GameFocus.
    Quit,
}

impl StoredName for CloseAction {
    const ALL: &'static [Self] = &[Self::HideToTray, Self::Quit];

    fn key(self) -> &'static str {
        match self {
            Self::HideToTray => "tray",
            Self::Quit => "quit",
        }
    }
}

/// The user's settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Settings {
    /// How GameFocus works.
    pub(crate) mode: Mode,
    /// How long no game must run before the apps are started again.
    pub(crate) restore_delay: Duration,
    /// The interface language.
    pub(crate) language: Language,
    /// What the window's close button does.
    pub(crate) close_action: CloseAction,
    /// The theme of the window.
    pub(crate) theme: ThemeChoice,
    /// Whether GitHub is asked once a day for a newer version.
    pub(crate) check_updates: bool,
    /// Whether memory is freed for games.
    pub(crate) free_memory: bool,
    /// Whether Windows Update is paused while games run.
    pub(crate) pause_updates: bool,
}

/// Where and how big the window was, in logical points: its normal (not maximized) place, and whether it was
/// maximized.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WindowPlace {
    /// Left edge of the window's frame.
    pub(crate) left: f32,
    /// Top edge of the window's frame.
    pub(crate) top: f32,
    /// Inner width.
    pub(crate) width: f32,
    /// Inner height.
    pub(crate) height: f32,
    /// Whether the window was maximized.
    pub(crate) maximized: bool,
}

/// An app closed by GameFocus, with how to start it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClosedApp {
    /// The app.
    pub(crate) app_id: AppId,
    /// How it was started, read when it was closed.
    pub(crate) launch: Launch,
}

/// The settings database.
#[derive(Debug)]
pub(crate) struct Store {
    /// The open database.
    connection: Connection,
}

impl Store {
    /// The database file in the user's data folder; the folder is made when missing.
    ///
    /// # Errors
    ///
    /// Fails when `%LOCALAPPDATA%` is not set or the folder cannot be made.
    pub(crate) fn default_path() -> Result<PathBuf, StoreError> {
        let base: PathBuf = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "%LOCALAPPDATA% is not set"))?;
        let folder: PathBuf = base.join(APP_NAME);
        std::fs::create_dir_all(&folder)?;
        Ok(folder.join(format!("{APP_NAME}.sqlite")))
    }

    /// Opens (and if needed creates) the database at `path`.
    ///
    /// # Errors
    ///
    /// Fails when SQLite cannot open or set it up.
    pub(crate) fn open(path: &Path) -> Result<Self, StoreError> {
        Self::set_up(Connection::open(path)?)
    }

    /// A database in memory, for tests.
    #[cfg(test)]
    ///
    /// # Errors
    ///
    /// Fails when SQLite cannot set it up.
    pub(crate) fn in_memory() -> Result<Self, StoreError> {
        Self::set_up(Connection::open_in_memory()?)
    }

    /// Creates the tables of `connection` when missing.
    fn set_up(connection: Connection) -> Result<Self, StoreError> {
        connection.busy_timeout(BUSY_TIMEOUT)?;
        connection.execute_batch(SCHEMA)?;
        Ok(Self { connection })
    }

    /// Every app of both lists, in the order added.
    ///
    /// # Errors
    ///
    /// Fails when SQLite fails.
    pub(crate) fn apps(&self) -> Result<Vec<App>, StoreError> {
        let mut statement: rusqlite::Statement<'_> = self.connection.prepare(
            "SELECT id, kind, name, exe_path, program, arguments, directory, origin, elevated FROM apps ORDER BY id",
        )?;
        let rows: Vec<Option<App>> = statement
            .query_map([], |row: &Row<'_>| {
                let kind: String = row.get(1)?;
                let launch: Launch = launch_from(row, 4)?;
                Ok(AppKind::from_key(&kind).map(|kind: AppKind| App {
                    id: AppId(row.get(0).unwrap_or_default()),
                    kind,
                    name: row.get(2).unwrap_or_default(),
                    exe_path: PathBuf::from(row.get::<_, String>(3).unwrap_or_default()),
                    launch,
                }))
            })?
            .collect::<Result<Vec<Option<App>>, rusqlite::Error>>()?;
        Ok(rows.into_iter().flatten().collect())
    }

    /// Adds `app` to its list.
    ///
    /// # Errors
    ///
    /// Fails when SQLite fails.
    pub(crate) fn add_app(&self, app: &NewApp) -> Result<App, StoreError> {
        let launch: &Launch = &app.launch;
        self.connection.execute(
            "INSERT INTO apps (kind, name, exe_path, program, arguments, directory, origin, elevated)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                app.kind.key(),
                app.name,
                app.exe_path.to_string_lossy(),
                launch.program.to_string_lossy(),
                launch.arguments,
                launch.directory.as_ref().map(|directory: &PathBuf| directory.to_string_lossy().into_owned()),
                launch.origin.key(),
                launch.elevated,
            ],
        )?;
        Ok(App {
            id: AppId(self.connection.last_insert_rowid()),
            kind: app.kind,
            name: app.name.clone(),
            exe_path: app.exe_path.clone(),
            launch: app.launch.clone(),
        })
    }

    /// Gives the app `id` the name `name`.
    ///
    /// # Errors
    ///
    /// Fails when SQLite fails.
    pub(crate) fn rename_app(&self, id: AppId, name: &str) -> Result<(), StoreError> {
        self.connection.execute("UPDATE apps SET name = ?1 WHERE id = ?2", rusqlite::params![name, id.0])?;
        Ok(())
    }

    /// Removes the app `id` from its list (and from the closed apps).
    ///
    /// # Errors
    ///
    /// Fails when SQLite fails.
    pub(crate) fn remove_app(&self, id: AppId) -> Result<(), StoreError> {
        self.connection.execute("DELETE FROM apps WHERE id = ?1", [id.0])?;
        Ok(())
    }

    /// The apps closed by GameFocus and not started again yet.
    ///
    /// # Errors
    ///
    /// Fails when SQLite fails.
    pub(crate) fn closed(&self) -> Result<Vec<ClosedApp>, StoreError> {
        let mut statement: rusqlite::Statement<'_> = self
            .connection
            .prepare("SELECT app_id, program, arguments, directory, origin, elevated FROM closed ORDER BY app_id")?;
        let rows: Vec<ClosedApp> = statement
            .query_map([], |row: &Row<'_>| Ok(ClosedApp { app_id: AppId(row.get(0)?), launch: launch_from(row, 1)? }))?
            .collect::<Result<Vec<ClosedApp>, rusqlite::Error>>()?;
        Ok(rows)
    }

    /// Adds `apps` to the closed ones (an app closed again keeps its newer launch).
    ///
    /// # Errors
    ///
    /// Fails when SQLite fails.
    pub(crate) fn add_closed(&mut self, apps: &[ClosedApp]) -> Result<(), StoreError> {
        let transaction: rusqlite::Transaction<'_> = self.connection.transaction()?;
        for app in apps {
            let launch: &Launch = &app.launch;
            transaction.execute(
                "INSERT OR REPLACE INTO closed (app_id, program, arguments, directory, origin, elevated)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    app.app_id.0,
                    launch.program.to_string_lossy(),
                    launch.arguments,
                    launch.directory.as_ref().map(|directory: &PathBuf| directory.to_string_lossy().into_owned()),
                    launch.origin.key(),
                    launch.elevated,
                ],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Forgets that the apps `ids` are closed (they were started again, or the user did it).
    ///
    /// # Errors
    ///
    /// Fails when SQLite fails.
    pub(crate) fn remove_closed(&mut self, ids: &[AppId]) -> Result<(), StoreError> {
        let transaction: rusqlite::Transaction<'_> = self.connection.transaction()?;
        for id in ids {
            transaction.execute("DELETE FROM closed WHERE app_id = ?1", [id.0])?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// The settings; a missing language is that of Windows, saved right away.
    ///
    /// # Errors
    ///
    /// Fails when SQLite fails.
    pub(crate) fn settings(&self) -> Result<Settings, StoreError> {
        let mode: Mode = self.setting("mode")?.and_then(|key: String| Mode::from_key(&key)).unwrap_or_default();
        let restore_delay: Duration = self
            .setting("restore_delay")?
            .and_then(|seconds: String| seconds.parse::<u64>().ok())
            .map_or(DEFAULT_RESTORE_DELAY, |seconds: u64| Duration::from_secs(seconds.min(MAX_RESTORE_DELAY_SECONDS)));
        let language: Language = match self.setting("language")?.and_then(|key: String| Language::from_key(&key)) {
            Some(language) => language,
            None => {
                let language: Language = Language::of_system();
                self.set_setting("language", language.key())?;
                language
            }
        };
        let close_action: CloseAction = self
            .setting("close_action")?
            .and_then(|key: String| CloseAction::from_key(&key))
            .unwrap_or_default();
        let theme: ThemeChoice =
            self.setting("theme")?.and_then(|key: String| ThemeChoice::from_key(&key)).unwrap_or_default();
        // On unless turned off.
        let check_updates: bool = self.setting("check_updates")?.is_none_or(|value: String| value != "0");
        let free_memory: bool = self.setting("free_memory")?.is_some_and(|value: String| value == "1");
        let pause_updates: bool = self.setting("pause_updates")?.is_some_and(|value: String| value == "1");
        Ok(Settings { mode, restore_delay, language, close_action, theme, check_updates, free_memory, pause_updates })
    }

    /// Saves `settings`.
    ///
    /// # Errors
    ///
    /// Fails when SQLite fails.
    pub(crate) fn save_settings(&self, settings: &Settings) -> Result<(), StoreError> {
        self.set_setting("mode", settings.mode.key())?;
        self.set_setting("restore_delay", &settings.restore_delay.as_secs().to_string())?;
        self.set_setting("language", settings.language.key())?;
        self.set_setting("close_action", settings.close_action.key())?;
        self.set_setting("theme", settings.theme.key())?;
        self.set_setting("check_updates", if settings.check_updates { "1" } else { "0" })?;
        self.set_setting("free_memory", if settings.free_memory { "1" } else { "0" })?;
        self.set_setting("pause_updates", if settings.pause_updates { "1" } else { "0" })
    }

    /// The end of the pause of Windows Update that GameFocus made and has not resumed yet; `None` if there is none.
    ///
    /// # Errors
    ///
    /// Fails when SQLite fails.
    pub(crate) fn updates_paused_until(&self) -> Result<Option<String>, StoreError> {
        Ok(self.setting("updates_paused_until")?.filter(|until: &String| !until.is_empty()))
    }

    /// Remembers the end of the pause of Windows Update that GameFocus made (`None`: it was resumed).
    ///
    /// # Errors
    ///
    /// Fails when SQLite fails.
    pub(crate) fn set_updates_paused_until(&self, until: Option<&str>) -> Result<(), StoreError> {
        self.set_setting("updates_paused_until", until.unwrap_or_default())
    }

    /// When the daily update check last got GitHub's answer, in seconds since 1970; `None` if never.
    ///
    /// # Errors
    ///
    /// Fails when SQLite fails.
    pub(crate) fn last_update_check(&self) -> Result<Option<u64>, StoreError> {
        Ok(self.setting("last_update_check")?.and_then(|value: String| value.parse::<u64>().ok()))
    }

    /// Remembers that the daily update check got GitHub's answer at `at` (seconds since 1970).
    ///
    /// # Errors
    ///
    /// Fails when SQLite fails.
    pub(crate) fn set_last_update_check(&self, at: u64) -> Result<(), StoreError> {
        self.set_setting("last_update_check", &at.to_string())
    }

    /// The window's place when GameFocus last quit; `None` if never stored or unreadable.
    ///
    /// # Errors
    ///
    /// Fails when SQLite fails.
    pub(crate) fn window_place(&self) -> Result<Option<WindowPlace>, StoreError> {
        let number = |key: &str| -> Result<Option<f32>, StoreError> {
            Ok(self
                .setting(key)?
                .and_then(|value: String| value.parse::<f32>().ok())
                .filter(|value: &f32| value.is_finite()))
        };
        let (Some(left), Some(top), Some(width), Some(height)) =
            (number("window_left")?, number("window_top")?, number("window_width")?, number("window_height")?)
        else {
            return Ok(None);
        };
        let maximized: bool = self.setting("window_maximized")?.is_some_and(|value: String| value == "1");
        Ok(Some(WindowPlace { left, top, width, height, maximized }))
    }

    /// Stores the window's place `place`.
    ///
    /// # Errors
    ///
    /// Fails when SQLite fails.
    pub(crate) fn save_window_place(&self, place: &WindowPlace) -> Result<(), StoreError> {
        self.set_setting("window_left", &place.left.to_string())?;
        self.set_setting("window_top", &place.top.to_string())?;
        self.set_setting("window_width", &place.width.to_string())?;
        self.set_setting("window_height", &place.height.to_string())?;
        self.set_setting("window_maximized", if place.maximized { "1" } else { "0" })
    }

    /// Whether the window was hidden to the tray when GameFocus last quit.
    ///
    /// # Errors
    ///
    /// Fails when SQLite fails.
    pub(crate) fn window_hidden(&self) -> Result<bool, StoreError> {
        Ok(self.setting("window_hidden")?.is_some_and(|value: String| value == "1"))
    }

    /// Stores whether the window is hidden to the tray (`hidden`).
    ///
    /// # Errors
    ///
    /// Fails when SQLite fails.
    pub(crate) fn save_window_hidden(&self, hidden: bool) -> Result<(), StoreError> {
        self.set_setting("window_hidden", if hidden { "1" } else { "0" })
    }

    /// The stored value of the setting `key`.
    fn setting(&self, key: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .connection
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row: &Row<'_>| row.get(0))
            .optional()?)
    }

    /// Stores `value` as the setting `key`.
    fn set_setting(&self, key: &str, value: &str) -> Result<(), StoreError> {
        self.connection
            .execute("INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)", [key, value])?;
        Ok(())
    }
}

/// The launch stored in the columns of `row` from `first` on: program, arguments, directory, origin, elevated.
fn launch_from(row: &Row<'_>, first: usize) -> rusqlite::Result<Launch> {
    let column = |offset: usize| -> usize { first.saturating_add(offset) };
    let origin: String = row.get(column(3))?;
    Ok(Launch {
        program: PathBuf::from(row.get::<_, String>(column(0))?),
        arguments: row.get(column(1))?,
        directory: row.get::<_, Option<String>>(column(2))?.map(PathBuf::from),
        // An unknown origin reads as the running command line.
        origin: LaunchOrigin::from_key(&origin).unwrap_or(LaunchOrigin::Running),
        elevated: row.get(column(4))?,
    })
}

impl StoredName for LaunchOrigin {
    const ALL: &'static [Self] = &[Self::Package, Self::Autostart, Self::Running, Self::User];

    fn key(self) -> &'static str {
        match self {
            Self::Package => "package",
            Self::Autostart => "autostart",
            Self::Running => "running",
            Self::User => "user",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A launch of the tests.
    fn launch(arguments: &str) -> Launch {
        Launch {
            program: PathBuf::from(r"C:\A\tg.exe"),
            arguments: arguments.to_owned(),
            directory: Some(PathBuf::from(r"C:\A")),
            origin: LaunchOrigin::Autostart,
            elevated: false,
        }
    }

    /// Apps are kept with their launch; removing one also forgets it was closed.
    #[test]
    fn keeps_apps_and_closed_ones() {
        let mut store: Store = Store::in_memory().expect("store");
        let new: NewApp = NewApp {
            kind: AppKind::Background,
            name: String::from("Telegram"),
            exe_path: PathBuf::from(r"C:\A\tg.exe"),
            launch: launch("-autostart"),
        };
        let app: App = store.add_app(&new).expect("added");
        assert_eq!(store.apps().expect("apps"), vec![app.clone()]);
        let closed: ClosedApp = ClosedApp { app_id: app.id, launch: launch("") };
        store.add_closed(std::slice::from_ref(&closed)).expect("closed");
        let newer: ClosedApp = ClosedApp { app_id: app.id, launch: launch("-x") };
        store.add_closed(std::slice::from_ref(&newer)).expect("closed again");
        assert_eq!(store.closed().expect("closed"), vec![newer]);
        store.remove_app(app.id).expect("removed");
        assert!(store.apps().expect("apps").is_empty());
        assert!(store.closed().expect("closed").is_empty());
    }

    /// Settings come back as saved; without any, the defaults and a language are given and the language is kept.
    #[test]
    fn keeps_settings() {
        let store: Store = Store::in_memory().expect("store");
        let first: Settings = store.settings().expect("settings");
        assert_eq!((first.mode, first.restore_delay), (Mode::Auto, DEFAULT_RESTORE_DELAY));
        assert_eq!(first.close_action, CloseAction::HideToTray);
        assert!(first.check_updates, "on by default");
        assert!(!first.free_memory, "off by default");
        assert!(!first.pause_updates, "off by default");
        let changed: Settings = Settings {
            mode: Mode::Manual,
            restore_delay: Duration::from_secs(40),
            language: Language::Russian,
            close_action: CloseAction::Quit,
            theme: ThemeChoice::Light,
            check_updates: false,
            free_memory: true,
            pause_updates: true,
        };
        store.save_settings(&changed).expect("saved");
        assert_eq!(store.settings().expect("settings"), changed);
        assert_eq!(store.last_update_check().expect("read"), None);
        store.set_last_update_check(1_800_000_000).expect("stored");
        assert_eq!(store.last_update_check().expect("read"), Some(1_800_000_000));
        assert_eq!(store.updates_paused_until().expect("read"), None);
        store.set_updates_paused_until(Some("2026-12-06T06:15:32Z")).expect("stored");
        assert_eq!(store.updates_paused_until().expect("read").as_deref(), Some("2026-12-06T06:15:32Z"));
        store.set_updates_paused_until(None).expect("stored");
        assert_eq!(store.updates_paused_until().expect("read"), None);
    }

    /// The window's place and its hidden state come back as stored; before anything is stored, there is no place.
    #[test]
    fn keeps_the_window() {
        let store: Store = Store::in_memory().expect("store");
        assert_eq!(store.window_place().expect("read"), None);
        assert!(!store.window_hidden().expect("read"));
        let place: WindowPlace =
            WindowPlace { left: -1200.5, top: 40.0, width: 1000.0, height: 600.25, maximized: true };
        store.save_window_place(&place).expect("stored");
        store.save_window_hidden(true).expect("stored");
        assert_eq!(store.window_place().expect("read"), Some(place));
        assert!(store.window_hidden().expect("read"));
    }
}
