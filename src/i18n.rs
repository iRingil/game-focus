//! Interface languages: English (the main one) and Russian, and every text the user sees in both.
#![allow(dead_code, reason = "wired into the app in a later step")]

use windows::Win32::Globalization::GetUserDefaultUILanguage;

/// Primary language id of Russian in a Windows LANGID (its low 10 bits).
const LANG_RUSSIAN: u16 = 0x19;

/// Mask of the primary language in a Windows LANGID.
const PRIMARY_LANGUAGE_MASK: u16 = 0x3FF;

/// An interface language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Language {
    /// English.
    #[default]
    English,
    /// Russian.
    Russian,
}

impl Language {
    /// All languages, in the order offered.
    pub(crate) const ALL: [Self; 2] = [Self::English, Self::Russian];

    /// The language of the Windows interface: Russian for Russian, English for anything else.
    pub(crate) fn of_system() -> Self {
        // SAFETY: plain query without arguments.
        let language: u16 = unsafe { GetUserDefaultUILanguage() };
        if language & PRIMARY_LANGUAGE_MASK == LANG_RUSSIAN { Self::Russian } else { Self::English }
    }

    /// The name stored in the settings.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Russian => "ru",
        }
    }

    /// The language stored as `key`, if it is one.
    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|language: &Self| language.key() == key)
    }

    /// The language's own name, as offered in the settings.
    pub(crate) fn native_name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Russian => "Русский",
        }
    }

    /// The text `text` in this language; `{0}`, `{1}` mark the places of values ([`fill`]).
    pub(crate) fn text(self, text: Text) -> &'static str {
        let (english, russian): (&'static str, &'static str) = text.both();
        match self {
            Self::English => english,
            Self::Russian => russian,
        }
    }
}

/// A text of the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Text {
    /// Mode switch label.
    Mode,
    /// Auto mode.
    ModeAuto,
    /// Manual mode.
    ModeManual,
    /// What Auto mode does.
    ModeAutoHint,
    /// What Manual mode does.
    ModeManualHint,
    /// Button: close the background apps.
    CloseAll,
    /// Button: start the background apps.
    StartAll,
    /// The list of background apps.
    BackgroundApps,
    /// The list of games.
    Games,
    /// Button: add from the running apps.
    AddRunning,
    /// Button: add a game by its exe file.
    ChooseExe,
    /// Button: remove from the list.
    Remove,
    /// Button: start a game.
    Play,
    /// An app of the list runs.
    Running,
    /// An app of the list was closed by GameFocus.
    ClosedByUs,
    /// The background list is empty.
    NoBackgroundApps,
    /// The game list is empty.
    NoGames,
    /// Status: Auto mode waits for a game.
    StatusWatching,
    /// Status: a game runs; {0} its name, {1} how many apps are closed.
    StatusPlaying,
    /// Status: the apps come back in {0} seconds.
    StatusRestoring,
    /// Status: Manual mode, apps as the user left them.
    StatusManual,
    /// Status: {0} apps are closed.
    StatusClosed,
    /// Status: closing the apps.
    StatusClosing,
    /// Status: starting the apps.
    StatusStarting,
    /// Settings section.
    Settings,
    /// Restore delay setting, in seconds.
    RestoreDelay,
    /// Language setting.
    Language,
    /// Autostart setting.
    StartWithWindows,
    /// Picker title for background apps.
    PickBackground,
    /// Picker title for games.
    PickGame,
    /// Search field hint.
    Search,
    /// The picker found nothing.
    NothingFound,
    /// Button: add the picked app.
    Add,
    /// Button: close a dialog.
    Close,
    /// Tray menu: open the window.
    TrayOpen,
    /// Tray menu: quit.
    TrayExit,
    /// Notification: these apps did not close; {0} their names.
    NotClosed,
    /// Notification: these apps did not start; {0} their names.
    NotStarted,
    /// A problem: {0} what went wrong.
    Problem,
}

impl Text {
    /// The text in English and in Russian.
    fn both(self) -> (&'static str, &'static str) {
        match self {
            Self::Mode => ("Mode", "Режим"),
            Self::ModeAuto => ("Auto", "Авто"),
            Self::ModeManual => ("Manual", "Вручную"),
            Self::ModeAutoHint => (
                "Closes the background apps while a game from the list runs, and starts them again after it.",
                "Закрывает фоновые программы, пока запущена игра из списка, и запускает их снова после неё.",
            ),
            Self::ModeManualHint => (
                "The background apps are closed and started with the buttons.",
                "Фоновые программы закрываются и запускаются кнопками.",
            ),
            Self::CloseAll => ("Close all", "Закрыть все"),
            Self::StartAll => ("Start all", "Запустить все"),
            Self::BackgroundApps => ("Background apps", "Фоновые программы"),
            Self::Games => ("Games", "Игры"),
            Self::AddRunning => ("Add running…", "Добавить запущенную…"),
            Self::ChooseExe => ("Choose exe…", "Выбрать exe…"),
            Self::Remove => ("Remove", "Убрать"),
            Self::Play => ("Play", "Играть"),
            Self::Running => ("running", "запущена"),
            Self::ClosedByUs => ("closed", "закрыта"),
            Self::NoBackgroundApps => (
                "No background apps yet. Add the ones to close while you play.",
                "Фоновых программ пока нет. Добавьте те, что закрывать во время игры.",
            ),
            Self::NoGames => (
                "No games yet. Add a running game, or choose its exe.",
                "Игр пока нет. Добавьте запущенную игру или выберите её exe.",
            ),
            Self::StatusWatching => ("Waiting for a game", "Жду запуска игры"),
            Self::StatusPlaying => ("{0} is running, {1} apps closed", "Запущена {0}, закрыто программ: {1}"),
            Self::StatusRestoring => ("The apps start again in {0} s", "Программы запустятся через {0} с"),
            Self::StatusManual => ("Background apps as you left them", "Фоновые программы как есть"),
            Self::StatusClosed => ("{0} apps closed", "Закрыто программ: {0}"),
            Self::StatusClosing => ("Closing the apps…", "Закрываю программы…"),
            Self::StatusStarting => ("Starting the apps…", "Запускаю программы…"),
            Self::Settings => ("Settings", "Настройки"),
            Self::RestoreDelay => ("Start the apps after the game in, s", "Запускать программы после игры через, с"),
            Self::Language => ("Language", "Язык"),
            Self::StartWithWindows => ("Start with Windows", "Запускать вместе с Windows"),
            Self::PickBackground => ("Add background apps", "Добавить фоновые программы"),
            Self::PickGame => ("Add a game", "Добавить игру"),
            Self::Search => ("Search", "Поиск"),
            Self::NothingFound => ("Nothing found", "Ничего не найдено"),
            Self::Add => ("Add", "Добавить"),
            Self::Close => ("Close", "Закрыть"),
            Self::TrayOpen => ("Open GameFocus", "Открыть GameFocus"),
            Self::TrayExit => ("Exit", "Выход"),
            Self::NotClosed => ("Not closed: {0}", "Не закрылись: {0}"),
            Self::NotStarted => ("Not started: {0}", "Не запустились: {0}"),
            Self::Problem => ("Problem: {0}", "Ошибка: {0}"),
        }
    }
}

/// `template` with `{0}`, `{1}`, … replaced by `values` in order.
pub(crate) fn fill(template: &str, values: &[&str]) -> String {
    let mut text: String = template.to_owned();
    for (index, value) in values.iter().enumerate() {
        text = text.replace(&format!("{{{index}}}"), value);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values go into their places.
    #[test]
    fn fills_the_places() {
        assert_eq!(fill("{0} is running, {1} apps closed", &["S2", "5"]), "S2 is running, 5 apps closed");
    }

    /// Both languages have the same places in every text with values.
    #[test]
    fn translations_keep_the_places() {
        let texts: [Text; 5] =
            [Text::StatusPlaying, Text::StatusRestoring, Text::StatusClosed, Text::NotClosed, Text::NotStarted];
        for text in texts {
            for place in ["{0}", "{1}"] {
                assert_eq!(
                    Language::English.text(text).contains(place),
                    Language::Russian.text(text).contains(place),
                    "{text:?} {place}"
                );
            }
        }
    }

    /// Languages read back as stored.
    #[test]
    fn languages_round_trip() {
        for language in Language::ALL {
            assert_eq!(Language::from_key(language.key()), Some(language));
        }
    }
}
