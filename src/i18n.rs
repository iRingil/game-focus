//! Interface languages: English (the main one) and Russian, and every text the user sees in both.

use windows::Win32::Globalization::GetUserDefaultUILanguage;

use crate::engine::store::StoredName;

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

impl StoredName for Language {
    const ALL: &'static [Self] = &[Self::English, Self::Russian];

    fn key(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Russian => "ru",
        }
    }
}

impl Language {
    /// The language of the Windows interface: Russian for Russian, English for anything else.
    pub(crate) fn of_system() -> Self {
        // SAFETY: plain query without arguments.
        let language: u16 = unsafe { GetUserDefaultUILanguage() };
        if language & PRIMARY_LANGUAGE_MASK == LANG_RUSSIAN { Self::Russian } else { Self::English }
    }

    /// The language's own name, as offered in the settings.
    pub(crate) fn native_name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Russian => "Русский",
        }
    }

    /// The mark between the whole and the decimal part of a number.
    pub(crate) fn decimal_mark(self) -> &'static str {
        match self {
            Self::English => ".",
            Self::Russian => ",",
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
    /// Auto mode.
    ModeAuto,
    /// Manual mode.
    ModeManual,
    /// What Auto mode does.
    ModeAutoHint,
    /// What Manual mode does.
    ModeManualHint,
    /// Info mark of the mode switch: how the two modes differ.
    ModesInfo,
    /// Button: close the background apps.
    CloseAll,
    /// Button: start the background apps.
    StartAll,
    /// The list of background apps.
    BackgroundApps,
    /// The list of games.
    Games,
    /// Button: add background apps from the running ones.
    AddRunning,
    /// Button: choose an exe file.
    ChooseExe,
    /// Button: start a game.
    Play,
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
    /// Title of the dialog adding a game.
    AddGame,
    /// Game dialog: the game's exe.
    GameExe,
    /// Info of the game's exe.
    GameExeInfo,
    /// Game dialog: arguments.
    Arguments,
    /// Hint in an arguments field.
    Optional,
    /// Info of the game's arguments.
    GameArgumentsInfo,
    /// Game dialog: the game starts through a launcher.
    ByLauncher,
    /// Info of the launcher switch.
    ByLauncherInfo,
    /// Game dialog: the launcher's exe.
    LauncherExe,
    /// Info of the launcher's exe.
    LauncherExeInfo,
    /// Info of the launcher's arguments.
    LauncherArgumentsInfo,
    /// Game dialog: no game exe chosen.
    NoGameExe,
    /// Game dialog: no launcher exe chosen.
    NoLauncherExe,
    /// Game dialog: the game's path is not an exe file.
    GameNotFound,
    /// Game dialog: the launcher's path is not an exe file.
    LauncherNotFound,
    /// Game dialog: the game is in the list already.
    GameListed,
    /// Game dialog: start with administrator rights.
    RunAsAdmin,
    /// Info of the administrator switch.
    RunAsAdminInfo,
    /// Event: GameFocus started.
    EventStarted,
    /// Event: {0} the game running now.
    EventGameRunning,
    /// Event: {0} the game that ended.
    EventGameEnded,
    /// Event: Play started {0}.
    EventLaunched,
    /// Event: {0} apps closed, {1} memory freed.
    EventAppsClosed,
    /// Event: {0} apps started.
    EventAppsStarted,
    /// Status bar: memory was freed for games; {0} how much less is in use.
    EventMemoryFreed,
    /// Status bar: Windows Update was paused for games.
    EventUpdatesPaused,
    /// Status bar: Windows Update was resumed.
    EventUpdatesResumed,
    /// Status bar: Windows Update was left alone, paused or turned off already.
    EventUpdatesLeftAlone,
    /// Event: {0} the apps not closed.
    EventNotClosed,
    /// Event: {0} not started, its exe or folder {1} is not there.
    EventMissing,
    /// Event: {0} not started, {1} Windows' reason.
    EventRefused,
    /// Event: {0} not started, its exe path was never read.
    EventNoExePath,
    /// Event: {0} not started, no desktop (Explorer) to give it ordinary rights.
    EventNoDesktop,
    /// Event: {0} not started, the desktop (Explorer) runs with administrator rights.
    EventDesktopElevated,
    /// Event: the worker ended by an internal error.
    EventWatchingStopped,
    /// Question before removing an app: {0} its name.
    RemoveQuestion,
    /// Button: remove an app from its list.
    Remove,
    /// Problem: the settings were not saved; {0} the reason.
    ProblemSettingsNotSaved,
    /// Status bar: freeing memory for games failed; {0} why.
    ProblemFreeMemory,
    /// Status bar: pausing Windows Update failed; {0} why.
    ProblemPauseUpdates,
    /// Status bar: resuming Windows Update failed; {0} why.
    ProblemResumeUpdates,
    /// Reason: the Update Orchestrator service did not stop to be restarted.
    ReasonServiceNotStopped,
    /// Reason: GameFocus does not hold the privilege to flush the file cache.
    ReasonPrivilegeNotHeld,
    /// Message box: GameFocus could not start; {0} why, {1} the data folder with the log.
    StartFailed,
    /// Message box: GameFocus runs as another account than the one signed in; {0} that account, {1} the signed-in one.
    OtherAccount,
    /// Problem: a list was not changed; {0} the reason.
    ProblemListNotChanged,
    /// Problem: starting with Windows was not turned on or off; {0} the reason.
    ProblemStartWithWindows,
    /// Problem: the running app {0} was not added; {1} the reason.
    ProblemNotAdded,
    /// Reason: the exe path of a running app could not be read.
    ExePathUnreadable,
    /// Status bar: link opening the log.
    OpenLog,
    /// Tooltip of the log link: {0} the log's path.
    OpenLogHint,
    /// Button: add.
    Add,
    /// Button: cancel.
    Cancel,
    /// Search field hint.
    Search,
    /// The picker found nothing.
    NothingFound,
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
    /// Memory line: {0} in use of {1} in all.
    MemoryInUse,
    /// An app of the list does not run.
    NotRunning,
    /// Unit: gigabytes.
    Gigabytes,
    /// Unit: megabytes.
    Megabytes,
    /// Unit after the restore delay: seconds.
    Seconds,
    /// Picker: how to add, and what is not shown.
    PickerHint,
    /// Tooltip of the remove button.
    RemoveHint,
    /// Tooltip of the rename button.
    RenameHint,
    /// What starting with Windows does.
    StartWithWindowsHint,
    /// Notification and status bar: version {0} of GameFocus is published.
    UpdateAvailable,
    /// Setting: ask GitHub once a day for a newer version.
    CheckUpdates,
    /// Info mark of the update setting.
    CheckUpdatesInfo,
    /// Settings tab, and its title: about GameFocus.
    About,
    /// Settings tab: how GameFocus works.
    TabGeneral,
    /// Settings tab: the language and the theme.
    TabAppearance,
    /// Settings tab: what GameFocus does around a game besides closing apps.
    TabAdvanced,
    /// Setting: free memory for games (a game starts in Auto mode, Close all in Manual mode).
    FreeMemory,
    /// Info of the memory setting.
    FreeMemoryInfo,
    /// Setting: pause Windows Update while games run.
    PauseUpdates,
    /// Info of the update pause setting.
    PauseUpdatesInfo,
    /// About: what GameFocus does.
    AboutSummary,
    /// About: {0} the version.
    Version,
    /// About: button asking GitHub now.
    CheckNow,
    /// About: the check is running.
    Checking,
    /// About: no newer version.
    UpToDate,
    /// About: the repository has no releases.
    NoReleases,
    /// About: {0} the newer version.
    NewerVersion,
    /// About: link to the release page.
    Download,
    /// About: {0} why the check failed.
    CheckFailed,
    /// About: link to the site.
    Website,
    /// About: link to the repository.
    SourceCode,
    /// About: row of the feedback links.
    Feedback,
    /// About: link to a new issue.
    ReportProblem,
    /// About: link to private vulnerability reporting.
    ReportVulnerability,
    /// About: row of the license.
    License,
    /// About: link to the components' licenses.
    ThirdParty,
    /// About: row of the data folder.
    DataFolder,
    /// About: button opening the data folder.
    Open,
    /// Setting: what the window's close button does.
    CloseButton,
    /// Close button choice: hide to the tray.
    CloseHides,
    /// Close button choice: quit.
    CloseQuits,
    /// Info of the close button setting.
    CloseButtonInfo,
    /// Info of the restore delay setting.
    RestoreDelayInfo,
    /// Info of the language setting.
    LanguageInfo,
    /// Setting: the theme.
    Theme,
    /// Theme choice: as Windows.
    ThemeAuto,
    /// Theme choice: dark.
    ThemeDark,
    /// Theme choice: light.
    ThemeLight,
    /// Info of the theme setting.
    ThemeInfo,
    /// Memory legend: Windows and the apps not listed.
    LegendOther,
    /// Memory legend: the listed background apps.
    LegendBackground,
    /// Memory legend: what closing the background apps freed.
    LegendFreed,
    /// Memory legend: free memory.
    LegendFree,
}

impl Text {
    /// The text in English and in Russian.
    fn both(self) -> (&'static str, &'static str) {
        match self {
            Self::ModeAuto => ("Auto", "Авто"),
            Self::ModeManual => ("Manual", "Вручную"),
            Self::ModeAutoHint => (
                "Background apps close when a game from the list starts, and come back after it.",
                "Фоновые программы закрываются, когда запускается игра из списка, и возвращаются после неё.",
            ),
            Self::ModeManualHint => {
                ("Close and start the background apps yourself.", "Закрывайте и запускайте фоновые программы сами.")
            }
            Self::ModesInfo => (
                "Auto: GameFocus watches for the games in the list. When one starts, it closes the running background \
                 apps; after the game, once the delay set in Settings has passed, it starts them again.\n\nManual: \
                 nothing is watched. Close all and Start all close and start the background apps when you click them.",
                "Авто: GameFocus следит за играми из списка. Когда одна из них запускается, он закрывает работающие \
                 фоновые программы, а после игры, когда пройдёт заданная в настройках задержка, запускает их \
                 снова.\n\nВручную: слежения нет. Кнопки «Закрыть все» и «Запустить все» закрывают и запускают \
                 фоновые программы, когда вы их нажимаете.",
            ),
            Self::CloseAll => ("Close all", "Закрыть все"),
            Self::StartAll => ("Start all", "Запустить все"),
            Self::BackgroundApps => ("Background apps", "Фоновые программы"),
            Self::Games => ("Games", "Игры"),
            Self::AddRunning => ("Add…", "Добавить…"),
            Self::ChooseExe => ("Browse…", "Обзор…"),
            Self::Play => ("Play", "Играть"),
            Self::ClosedByUs => ("closed", "закрыта"),
            Self::NoBackgroundApps => (
                "Add the apps to close while you play: messengers, sync clients, monitors.",
                "Добавьте программы, которые закрывать во время игры: мессенджеры, синхронизацию, мониторинг.",
            ),
            Self::NoGames => (
                "Add a game with Browse: its exe, and its launcher if it starts through one.",
                "Добавьте игру через «Обзор»: её exe и лаунчер, если она запускается через него.",
            ),
            Self::StatusWatching => ("Waiting for a game", "Жду запуска игры"),
            Self::StatusPlaying => ("{0} is running, {1} apps closed", "Запущена {0}, закрыто программ: {1}"),
            Self::StatusRestoring => ("The apps start again in {0} s", "Программы запустятся через {0} с"),
            Self::StatusManual => ("Background apps are running", "Фоновые программы работают"),
            Self::StatusClosed => ("{0} apps closed", "Закрыто программ: {0}"),
            Self::StatusClosing => ("Closing the apps…", "Закрываю программы…"),
            Self::StatusStarting => ("Starting the apps…", "Запускаю программы…"),
            Self::Settings => ("Settings", "Настройки"),
            Self::RestoreDelay => ("Bring the apps back after a game", "Возвращать программы после игры"),
            Self::Language => ("Language", "Язык"),
            Self::StartWithWindows => ("Start with Windows", "Запускать вместе с Windows"),
            Self::PickBackground => ("Add background apps", "Добавить фоновые программы"),
            Self::AddGame => ("Add a game", "Добавить игру"),
            Self::GameExe => ("Game", "Игра"),
            Self::GameExeInfo => (
                "The game's own exe: background apps close when it starts.",
                "Exe самой игры: фоновые программы закрываются, когда запускается он.",
            ),
            Self::Arguments => ("Arguments", "Параметры"),
            Self::Optional => ("optional", "необязательно"),
            Self::GameArgumentsInfo => (
                "Passed to the game when Play starts it. Not used when a launcher starts the game.",
                "Передаются игре, когда её запускает «Играть». Не используются, если игру запускает лаунчер.",
            ),
            Self::ByLauncher => ("Starts through a launcher", "Запускается через лаунчер"),
            Self::ByLauncherInfo => (
                "For games that must start through their launcher (sign-in, server connection). Play starts the launcher; background apps close only when the game itself starts.",
                "Для игр, которые нужно запускать через лаунчер (вход, подключение к серверу). «Играть» запускает лаунчер; фоновые программы закрываются, только когда запустится сама игра.",
            ),
            Self::LauncherExe => ("Launcher", "Лаунчер"),
            Self::LauncherExeInfo => {
                ("What Play starts. GameFocus doesn't watch it.", "Его запускает «Играть». GameFocus за ним не следит.")
            }
            Self::LauncherArgumentsInfo => ("Passed to the launcher.", "Передаются лаунчеру."),
            Self::NoGameExe => ("Choose the game's exe file.", "Выберите exe-файл игры."),
            Self::NoLauncherExe => ("Choose the launcher's exe file.", "Выберите exe-файл лаунчера."),
            Self::GameNotFound => ("The game's exe file is not there.", "Exe-файла игры по этому пути нет."),
            Self::LauncherNotFound => {
                ("The launcher's exe file is not there.", "Exe-файла лаунчера по этому пути нет.")
            }
            Self::GameListed => ("This game is in the list already.", "Эта игра уже в списке."),
            Self::RunAsAdmin => ("Run as administrator", "Запускать от администратора"),
            Self::RunAsAdminInfo => (
                "For a game or launcher that needs administrator rights. Play starts it (the launcher, if set) with them, without asking: GameFocus has them already.",
                "Для игры или лаунчера, которым нужны права администратора. «Играть» запустит их (лаунчер, если он указан) с этими правами без запроса: у GameFocus они уже есть.",
            ),
            Self::EventStarted => ("GameFocus started", "GameFocus запущена"),
            Self::EventGameRunning => ("Game running: {0}", "Игра запущена: {0}"),
            Self::EventGameEnded => ("Game closed: {0}", "Игра закрыта: {0}"),
            Self::EventLaunched => ("Starting {0}", "Запускаю {0}"),
            Self::EventAppsClosed => ("Closed {0} apps, freed {1}", "Закрыто программ: {0}, освобождено {1}"),
            Self::EventAppsStarted => ("Started {0} apps", "Запущено программ: {0}"),
            Self::EventMemoryFreed => ("Memory freed: {0}", "Память освобождена: {0}"),
            Self::EventUpdatesPaused => ("Windows Update paused", "Обновления Windows приостановлены"),
            Self::EventUpdatesResumed => ("Windows Update resumed", "Обновления Windows возобновлены"),
            Self::EventUpdatesLeftAlone => (
                "Windows Update not paused: it is paused or turned off already",
                "Обновления Windows не приостановлены: они уже на паузе или отключены",
            ),
            Self::EventNotClosed => ("Could not close: {0}", "Не удалось закрыть: {0}"),
            Self::EventMissing => ("Could not start {0}: {1} is not there", "Не удалось запустить {0}: нет {1}"),
            Self::EventRefused => ("Could not start {0}: {1}", "Не удалось запустить {0}: {1}"),
            Self::EventNoExePath => (
                "Could not start {0}: the path of its exe is unknown",
                "Не удалось запустить {0}: путь к её exe-файлу неизвестен",
            ),
            Self::EventNoDesktop => (
                "Could not start {0}: no desktop (Explorer) to start it with ordinary rights",
                "Не удалось запустить {0}: нет рабочего стола (Проводника), чтобы запустить её с обычными правами",
            ),
            Self::EventDesktopElevated => (
                "Could not start {0}: Explorer runs with administrator rights; restart Explorer normally",
                "Не удалось запустить {0}: Проводник работает с правами администратора, перезапустите его обычным образом",
            ),
            Self::EventWatchingStopped => (
                "Watching stopped by an internal error: restart GameFocus",
                "Слежение остановилось из-за внутренней ошибки: перезапустите GameFocus",
            ),
            Self::RemoveQuestion => ("Remove {0} from the list?", "Убрать {0} из списка?"),
            Self::Remove => ("Remove", "Убрать"),
            Self::ProblemSettingsNotSaved => ("Settings not saved: {0}", "Настройки не сохранены: {0}"),
            Self::ProblemFreeMemory => ("Memory not freed: {0}", "Память не освобождена: {0}"),
            Self::ProblemPauseUpdates => {
                ("Windows Update not paused: {0}", "Обновления Windows не приостановлены: {0}")
            }
            Self::ProblemResumeUpdates => {
                ("Windows Update not resumed: {0}", "Обновления Windows не возобновлены: {0}")
            }
            Self::ReasonServiceNotStopped => (
                "the Update Orchestrator service did not stop to be restarted",
                "служба «Update Orchestrator» не остановилась для перезапуска",
            ),
            Self::ReasonPrivilegeNotHeld => (
                "Windows did not give GameFocus the right to flush the file cache",
                "Windows не дала GameFocus права сбросить файловый кэш",
            ),
            Self::StartFailed => (
                "GameFocus could not start: {0}\n\nThe log is in {1}",
                "GameFocus не удалось запустить: {0}\n\nЖурнал — в папке {1}",
            ),
            Self::OtherAccount => (
                "GameFocus was started with the rights of the account {0}, while {1} is signed in to Windows. It \
                 works only for the account signed in, and that account must be an administrator.\n\nSign in to \
                 Windows with an administrator account and start GameFocus there.",
                "GameFocus запущена с правами учётной записи {0}, а в Windows вошла {1}. Она работает только для \
                 вошедшей учётной записи, и эта запись должна быть администратором.\n\nВойдите в Windows под \
                 учётной записью администратора и запустите GameFocus в ней.",
            ),
            Self::ProblemListNotChanged => ("The list was not changed: {0}", "Список не изменён: {0}"),
            Self::ProblemStartWithWindows => {
                ("Start with Windows not changed: {0}", "Запуск вместе с Windows не изменён: {0}")
            }
            Self::ProblemNotAdded => ("Could not add {0}: {1}", "Не удалось добавить {0}: {1}"),
            Self::ExePathUnreadable => {
                ("the path of its exe could not be read", "не удалось прочитать путь к её exe-файлу")
            }
            Self::OpenLog => ("Log", "Журнал"),
            Self::OpenLogHint => ("Open the log: {0}", "Открыть журнал: {0}"),
            Self::Add => ("Add", "Добавить"),
            Self::Cancel => ("Cancel", "Отмена"),
            Self::Search => ("Search", "Поиск"),
            Self::NothingFound => ("Nothing found", "Ничего не найдено"),
            Self::Close => ("Close", "Закрыть"),
            Self::UpdateAvailable => (
                "GameFocus {0} is available: Settings → About has the link to download it",
                "Вышла GameFocus {0}: ссылка на загрузку — в «Настройки» → «О программе»",
            ),
            Self::CheckUpdates => ("Check for updates", "Проверять обновления"),
            Self::CheckUpdatesInfo => (
                "Once a day GameFocus asks GitHub whether a newer version is out, and tells you if it is. Nothing else is sent.",
                "Раз в день GameFocus спрашивает GitHub, вышла ли новая версия, и сообщает, если вышла. Больше ничего не отправляется.",
            ),
            Self::About => ("About", "О программе"),
            Self::TabGeneral => ("General", "Общие"),
            Self::TabAppearance => ("Appearance", "Оформление"),
            Self::TabAdvanced => ("Advanced", "Дополнительно"),
            Self::FreeMemory => ("Free memory for games", "Освобождать память для игр"),
            Self::FreeMemoryInfo => (
                "When a game starts in Auto mode, and on Close all in Manual mode, GameFocus moves the memory of all other programs out of RAM (games of the list and their launchers are left alone) and flushes the file cache of Windows. The programs load back what they use.",
                "Когда запускается игра в режиме «Авто» и по кнопке «Закрыть все» в режиме «Ручной», GameFocus выгружает из оперативной памяти память всех остальных программ (игры из списка и их лаунчеры не трогает) и сбрасывает файловый кэш Windows. Программы подгружают обратно то, чем пользуются.",
            ),
            Self::PauseUpdates => ("Pause Windows Update during games", "Пауза обновлений Windows на время игры"),
            Self::PauseUpdatesInfo => (
                "When a game starts in Auto mode, and on Close all in Manual mode, GameFocus pauses Windows Update the way Settings does and resumes it when the background apps start again. Updates already paused, or turned off by a service or a policy, are left alone. If a tweaker turns updates off for you, this is not needed.",
                "Когда запускается игра в режиме «Авто» и по кнопке «Закрыть все» в режиме «Ручной», GameFocus приостанавливает обновления Windows так же, как «Параметры», и возобновляет их, когда фоновые программы запускаются снова. Если обновления уже на паузе или отключены службой либо политикой, GameFocus их не трогает. Если обновления у вас отключены каким-либо твикером, эту опцию можно не включать.",
            ),
            Self::AboutSummary => (
                "Closes the background apps you choose while a game runs, and starts them again after it, the way they ran.",
                "Закрывает выбранные фоновые программы, пока идёт игра, и запускает их снова после неё — так, как они были запущены.",
            ),
            Self::Version => ("Version {0}", "Версия {0}"),
            Self::CheckNow => ("Check for updates", "Проверить обновления"),
            Self::Checking => ("Asking GitHub…", "Спрашиваю GitHub…"),
            Self::UpToDate => ("You have the latest version.", "У вас последняя версия."),
            Self::NoReleases => ("No releases are published yet.", "Выпусков пока нет."),
            Self::NewerVersion => ("Version {0} is available.", "Доступна версия {0}."),
            Self::Download => ("Download", "Скачать"),
            Self::CheckFailed => ("Couldn't check: {0}", "Не удалось проверить: {0}"),
            Self::Website => ("Website", "Сайт"),
            Self::SourceCode => ("Source code", "Исходный код"),
            Self::Feedback => ("Feedback", "Обратная связь"),
            Self::ReportProblem => ("Report a problem or idea", "Сообщить о проблеме или идее"),
            Self::ReportVulnerability => ("Report a vulnerability", "Сообщить об уязвимости"),
            Self::License => ("License", "Лицензия"),
            Self::ThirdParty => ("Third-party licenses", "Лицензии компонентов"),
            Self::DataFolder => ("Data folder", "Папка данных"),
            Self::Open => ("Open", "Открыть"),
            Self::TrayOpen => ("Open GameFocus", "Открыть GameFocus"),
            Self::TrayExit => ("Exit", "Выход"),
            Self::NotClosed => ("Not closed: {0}", "Не закрылись: {0}"),
            Self::NotStarted => ("Not started: {0}", "Не запустились: {0}"),
            Self::MemoryInUse => ("{0} of {1} in use", "Занято {0} из {1}"),
            Self::NotRunning => ("not running", "не запущена"),
            Self::Gigabytes => ("GB", "ГБ"),
            Self::Megabytes => ("MB", "МБ"),
            Self::Seconds => ("s", "с"),
            Self::PickerHint => (
                "Click an app to add it. Apps of Windows itself are not listed.",
                "Нажмите на программу, чтобы добавить её. Программы самой Windows не показаны.",
            ),
            Self::RemoveHint => ("Remove from the list", "Убрать из списка"),
            Self::RenameHint => {
                ("Rename (Enter saves, Esc cancels)", "Переименовать (Enter — сохранить, Esc — отменить)")
            }
            Self::StartWithWindowsHint => (
                "Starts hidden in the tray, with administrator rights, without asking.",
                "Запускается скрытой в трее, с правами администратора, без запроса.",
            ),
            Self::CloseButton => ("Window close button", "Крестик окна"),
            Self::CloseHides => ("Hides to the tray", "Сворачивает в трей"),
            Self::CloseQuits => ("Quits GameFocus", "Закрывает GameFocus"),
            Self::CloseButtonInfo => (
                "Hidden in the tray, GameFocus keeps watching for games. Exit in the tray menu always quits.",
                "Свёрнутая в трей, GameFocus продолжает следить за играми. «Выход» в меню трея закрывает её всегда.",
            ),
            Self::RestoreDelayInfo => (
                "How long no game must run before the background apps start again. A game restarted within this time \
                 keeps them closed.",
                "Сколько секунд после закрытия игры ждать, прежде чем запустить фоновые программы. Если игра за это \
                 время запустится снова, они останутся закрытыми.",
            ),
            Self::Theme => ("Theme", "Тема"),
            Self::ThemeAuto => ("As in Windows", "Как в Windows"),
            Self::ThemeDark => ("Dark", "Тёмная"),
            Self::ThemeLight => ("Light", "Светлая"),
            Self::ThemeInfo => (
                "As in Windows follows the app theme of Windows when it changes.",
                "«Как в Windows» следует за темой приложений Windows, когда она меняется.",
            ),
            Self::LegendOther => ("Windows and other apps", "Windows и другие программы"),
            Self::LegendBackground => ("Background apps", "Фоновые программы"),
            Self::LegendFreed => ("Freed", "Освобождено"),
            Self::LegendFree => ("Free", "Свободно"),
            Self::LanguageInfo => (
                "Picked from the language of Windows on the first start.",
                "При первом запуске выбирается по языку Windows.",
            ),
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
        let texts: [Text; 32] = [
            Text::StartFailed,
            Text::OtherAccount,
            Text::EventMemoryFreed,
            Text::ProblemFreeMemory,
            Text::ProblemPauseUpdates,
            Text::ProblemResumeUpdates,
            Text::EventGameRunning,
            Text::EventGameEnded,
            Text::EventLaunched,
            Text::EventAppsClosed,
            Text::EventAppsStarted,
            Text::EventNotClosed,
            Text::EventMissing,
            Text::EventRefused,
            Text::EventNoExePath,
            Text::EventNoDesktop,
            Text::EventDesktopElevated,
            Text::ProblemSettingsNotSaved,
            Text::ProblemListNotChanged,
            Text::ProblemStartWithWindows,
            Text::ProblemNotAdded,
            Text::RemoveQuestion,
            Text::UpdateAvailable,
            Text::Version,
            Text::NewerVersion,
            Text::CheckFailed,
            Text::StatusPlaying,
            Text::StatusRestoring,
            Text::StatusClosed,
            Text::NotClosed,
            Text::NotStarted,
            Text::MemoryInUse,
        ];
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

    /// No text has two spaces in a row: a long text broken over lines without `\` keeps the next line's indent. Read
    /// from this file, as `Text` doesn't list its variants; past the indent no line of it has two spaces in a row.
    #[test]
    fn no_double_spaces() {
        let double: String = " ".repeat(2);
        for (number, line) in include_str!("i18n.rs").lines().enumerate() {
            assert!(!line.trim_start().contains(&double), "i18n.rs:{}: {line}", number.saturating_add(1));
        }
    }

    /// Languages read back as stored.
    #[test]
    fn languages_round_trip() {
        for &language in Language::ALL {
            assert_eq!(Language::from_key(language.key()), Some(language));
        }
    }
}
