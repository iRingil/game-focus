//! The worker thread: watches the running processes, closes and starts the apps, and reports to the window.
//!
//! The window sends [`Command`]s and gets [`Status`] back, and [`Event`]s for its status bar; failures to close or
//! start an app also become toasts.

pub(crate) mod apps;
pub(crate) mod event;
pub(crate) mod store;
pub(crate) mod update;
pub(crate) mod watcher;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crate::engine::apps::{App, AppId, AppKind};
use crate::engine::event::{Event, EventKind, StartFailure};
use crate::engine::store::{ClosedApp, Store};
use crate::engine::update::{Check, Outcome};
use crate::engine::watcher::{Mode, Phase, Step, Watcher};
use crate::i18n::{Language, Text, fill};
use crate::system::autostart::{AutostartEntry, file_key};
use crate::system::control::{self, CloseOutcome, Launch, LaunchOrigin, StartError};
use crate::system::memory::{self, Emptied, MemoryError};
use crate::system::notify::Notifier;
use crate::system::process::{ExeGroup, LaunchInfo, MemoryUse, ProcessError};
use crate::system::updates::{self, UpdatesError};

/// How often the running processes are checked.
const POLL: Duration = Duration::from_secs(5);

/// Wait after the start before the first daily update check.
const UPDATE_CHECK_DELAY: Duration = Duration::from_secs(10);

/// How often the daily update check runs, in seconds.
const UPDATE_PERIOD_SECONDS: u64 = 24 * 60 * 60;

/// Wait before trying a failed update check again.
const UPDATE_RETRY: Duration = Duration::from_secs(60 * 60);

/// How long a closing app may take before it is terminated.
const CLOSE_GRACE: Duration = Duration::from_secs(5);

/// What the window asks the worker to do.
#[derive(Debug, Clone)]
pub(crate) enum Command {
    /// The lists changed: here they are, whole.
    Apps(Vec<App>),
    /// The mode changed.
    Mode(Mode),
    /// The restore delay changed.
    RestoreDelay(Duration),
    /// The language changed (for notifications).
    Language(Language),
    /// The daily update check was turned on or off.
    UpdateChecks(bool),
    /// Freeing memory for games was turned on or off.
    FreeMemory(bool),
    /// Pausing Windows Update while games run was turned on or off.
    PauseUpdates(bool),
    /// Close the running background apps (Manual mode).
    CloseAll,
    /// Start every background app that isn't running (Manual mode).
    StartAll,
    /// Start a game.
    Play(AppId),
    /// Measure the memory (the window is shown) or not.
    Measure(bool),
    /// Check the processes now (the window was opened).
    Refresh,
    /// End the worker.
    Quit,
}

/// What the worker is busy with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Busy {
    /// Closing apps.
    Closing,
    /// Starting apps.
    Starting,
}

/// The state shown in the window and the tray.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Status {
    /// The apps of both lists running now, with the memory each holds (private bytes).
    pub(crate) running: Vec<(AppId, u64)>,
    /// The apps closed by GameFocus and not started again yet.
    pub(crate) closed: Vec<AppId>,
    /// The game seen running (Auto mode).
    pub(crate) game: Option<AppId>,
    /// When the closed apps start again (Auto mode, after a game).
    pub(crate) restore_at: Option<Instant>,
    /// What the worker is doing right now.
    pub(crate) busy: Option<Busy>,
    /// The computer's memory use.
    pub(crate) memory: MemoryUse,
    /// The memory the closed apps held when they were closed, in bytes (0 when not known).
    pub(crate) freed: u64,
}

impl Status {
    /// The memory the app `id` holds, if it runs.
    pub(crate) fn memory_of(&self, id: AppId) -> Option<u64> {
        self.running.iter().find(|(running, _)| *running == id).map(|(_, bytes)| *bytes)
    }
}

/// The window's handle on the worker.
#[derive(Debug)]
pub(crate) struct Engine {
    /// Commands to the worker.
    commands: Sender<Command>,
    /// The worker's status reports.
    statuses: Receiver<Status>,
    /// What happened, for the status bar.
    events: Receiver<Event>,
    /// The worker thread, joined on [`Engine::stop`].
    thread: Option<thread::JoinHandle<()>>,
}

/// The settings the worker starts with.
#[derive(Debug, Clone)]
pub(crate) struct EngineSetup {
    /// Both lists.
    pub(crate) apps: Vec<App>,
    /// The mode.
    pub(crate) mode: Mode,
    /// The restore delay.
    pub(crate) restore_delay: Duration,
    /// The language of notifications.
    pub(crate) language: Language,
    /// Whether GitHub is asked once a day for a newer version.
    pub(crate) check_updates: bool,
    /// Whether memory is freed for games.
    pub(crate) free_memory: bool,
    /// Whether Windows Update is paused while games run.
    pub(crate) pause_updates: bool,
}

impl Engine {
    /// Starts the worker with its own connection to the database at `store_path`; `wake` is called after each status
    /// report.
    ///
    /// # Errors
    ///
    /// Fails when the database cannot be opened or the thread cannot be started.
    pub(crate) fn start(
        store_path: &Path,
        setup: EngineSetup,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, EngineError> {
        let store: Store =
            Store::open(store_path).map_err(|error: store::StoreError| EngineError(error.to_string()))?;
        let (commands, inbox): (Sender<Command>, Receiver<Command>) = mpsc::channel();
        let (outbox, statuses): (Sender<Status>, Receiver<Status>) = mpsc::channel();
        let (happened, events): (Sender<Event>, Receiver<Event>) = mpsc::channel();
        let thread: thread::JoinHandle<()> = thread::Builder::new()
            .name(String::from("engine"))
            .spawn(move || {
                Worker::new(store, setup, Outbox { statuses: outbox, events: happened }, Box::new(wake)).run(&inbox)
            })
            .map_err(|error: std::io::Error| EngineError(error.to_string()))?;
        Ok(Self { commands, statuses, events, thread: Some(thread) })
    }

    /// Sends `command` to the worker (lost silently if the worker has ended).
    pub(crate) fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    /// The latest status reported since the last call, if any.
    pub(crate) fn latest_status(&self) -> Option<Status> {
        self.statuses.try_iter().last()
    }

    /// The events since the last call, oldest first.
    pub(crate) fn new_events(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }

    /// Whether the worker has ended (by an internal error, unless it was stopped).
    pub(crate) fn has_ended(&self) -> bool {
        self.thread.as_ref().is_none_or(thread::JoinHandle::is_finished)
    }

    /// Ends the worker and waits for it (an app being closed or started finishes first).
    pub(crate) fn stop(&mut self) {
        self.send(Command::Quit);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::error!("the engine thread panicked");
        }
    }
}

/// Where the worker sends what it has to say.
struct Outbox {
    /// Status reports.
    statuses: Sender<Status>,
    /// Events.
    events: Sender<Event>,
}

/// The worker could not be started.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub(crate) struct EngineError(String);

/// The worker's state, on its own thread.
struct Worker {
    /// Its database connection: the closed apps.
    store: Store,
    /// Both lists.
    apps: Vec<App>,
    /// The mode.
    mode: Mode,
    /// The restore delay.
    restore_delay: Duration,
    /// The language of notifications.
    language: Language,
    /// Auto mode's state; `None` in Manual mode.
    watcher: Option<Watcher>,
    /// File ids of the exe paths seen since the processes were last read; emptied at each reading.
    file_ids: HashMap<PathBuf, Option<FileKey>>,
    /// Notifications of failures.
    notifier: Notifier,
    /// Status reports and events to the window.
    outbox: Outbox,
    /// Wakes the window after a report.
    wake: Box<dyn Fn() + Send>,
    /// The last status reported.
    reported: Option<Status>,
    /// Whether memory is measured: only while the window is shown.
    measure: bool,
    /// The memory each closed app held when GameFocus closed it, in bytes (not known after a restart of GameFocus).
    freed: HashMap<AppId, u64>,
    /// The game seen running at the last check.
    playing: Option<AppId>,
    /// Whether GitHub is asked once a day for a newer version.
    check_updates: bool,
    /// Whether memory is freed for games.
    free_memory: bool,
    /// Whether Windows Update is paused while games run.
    pause_updates: bool,
    /// When the worker started.
    started_at: Instant,
    /// The daily update check while it runs.
    update_check: Option<Check>,
    /// When a failed update check is tried again.
    update_retry_at: Option<Instant>,
}

/// What identifies a file across its names (hard links): its volume serial number and file index.
type FileKey = (u32, u32, u32);

impl Worker {
    /// A worker with `setup`; Auto mode starts restoring apps left closed.
    fn new(store: Store, setup: EngineSetup, outbox: Outbox, wake: Box<dyn Fn() + Send>) -> Self {
        let mut worker: Self = Self {
            store,
            apps: setup.apps,
            mode: setup.mode,
            restore_delay: setup.restore_delay,
            language: setup.language,
            watcher: None,
            file_ids: HashMap::new(),
            notifier: Notifier::new(),
            outbox,
            wake,
            reported: None,
            measure: true,
            freed: HashMap::new(),
            playing: None,
            check_updates: setup.check_updates,
            free_memory: setup.free_memory,
            pause_updates: setup.pause_updates,
            started_at: Instant::now(),
            update_check: None,
            update_retry_at: None,
        };
        worker.set_mode(setup.mode);
        // A pause left by GameFocus ended in the middle (no apps wait to come back): resume it.
        if worker.closed().is_empty() {
            worker.resume_updates();
        }
        worker
    }

    /// Handles commands and checks the processes until told to quit.
    fn run(mut self, inbox: &Receiver<Command>) {
        let mut next_check: Instant = Instant::now();
        loop {
            let now: Instant = Instant::now();
            if now >= next_check {
                self.check();
                self.check_updates_daily();
                next_check = Instant::now().checked_add(self.poll_interval()).unwrap_or_else(Instant::now);
            }
            let wait: Duration = next_check.saturating_duration_since(Instant::now());
            match inbox.recv_timeout(wait) {
                Ok(Command::Quit) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(command) => {
                    self.handle(command);
                    // The state may have changed: check again at once.
                    next_check = Instant::now();
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    /// How long until the next check: the poll interval, or less when the restore delay ends sooner.
    fn poll_interval(&self) -> Duration {
        let restore_in: Option<Duration> =
            self.watcher.as_ref().and_then(|watcher: &Watcher| watcher.restore_in(Instant::now()));
        restore_in.map_or(POLL, |left: Duration| left.min(POLL))
    }

    /// Carries out one command of the window.
    fn handle(&mut self, command: Command) {
        match command {
            Command::Apps(apps) => self.apps = apps,
            Command::Mode(mode) => self.set_mode(mode),
            Command::RestoreDelay(delay) => {
                self.restore_delay = delay;
                if let Some(watcher) = &mut self.watcher {
                    watcher.set_restore_delay(delay);
                }
            }
            Command::Language(language) => self.language = language,
            Command::UpdateChecks(on) => self.check_updates = on,
            Command::FreeMemory(on) => self.free_memory = on,
            Command::PauseUpdates(on) => self.pause_updates = on,
            Command::CloseAll => {
                self.close_apps();
                self.free_memory();
                self.pause_updates();
            }
            Command::StartAll => self.start_all(),
            Command::Play(id) => self.play(id),
            Command::Measure(measure) => {
                log::info!("memory measuring {}", if measure { "on" } else { "off" });
                self.measure = measure;
            }
            Command::Refresh | Command::Quit => {}
        }
    }

    /// Switches to `mode`: Auto starts watching (restoring apps still closed unless a game runs).
    fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.watcher = match mode {
            Mode::Auto => Some(Watcher::new(self.restore_delay, !self.closed().is_empty(), Instant::now())),
            Mode::Manual => None,
        };
    }

    /// Looks at the running processes, lets Auto mode decide, and reports the status.
    fn check(&mut self) {
        let groups: Vec<ExeGroup> = self.running_groups();
        let running: Vec<(AppId, u64)> = self.running_apps(&groups);
        // Only the game's own exe counts: its launcher alone is not playing yet.
        let game: Option<AppId> = self
            .apps
            .iter()
            .find(|app: &&App| app.kind == AppKind::Game && running.iter().any(|(id, _)| *id == app.id))
            .map(|app: &App| app.id);
        if game != self.playing {
            if let Some(ended) = self.playing.and_then(|id: AppId| self.name_of(id)) {
                self.tell(EventKind::GameEnded(ended));
            }
            if let Some(started) = game.and_then(|id: AppId| self.name_of(id)) {
                self.tell(EventKind::GameRunning(started));
            }
            self.playing = game;
        }
        let step: Option<Step> =
            self.watcher.as_mut().and_then(|watcher: &mut Watcher| watcher.update(game, Instant::now()));
        match step {
            Some(Step::CloseApps) => {
                self.close_apps();
                self.free_memory();
                self.pause_updates();
            }
            Some(Step::GameAgain) => {
                self.free_memory();
                self.report(running, None);
            }
            Some(Step::RestoreApps) => self.restore_apps(),
            None => self.report(running, None),
        }
    }

    /// The apps running in the user's session, grouped per exe; empty when the list cannot be read. The file ids
    /// remembered from the last reading are forgotten.
    fn running_groups(&mut self) -> Vec<ExeGroup> {
        self.file_ids.clear();
        ExeGroup::running_in_own_session()
            .inspect_err(|error: &ProcessError| log::warn!("cannot read the processes: {error}"))
            .unwrap_or_default()
    }

    /// The listed apps that have a group in `groups`, with the memory each holds.
    fn running_apps(&mut self, groups: &[ExeGroup]) -> Vec<(AppId, u64)> {
        let measure: bool = self.measure;
        let apps: Vec<(AppId, PathBuf)> = self.apps.iter().map(|app: &App| (app.id, app.exe_path.clone())).collect();
        apps.into_iter()
            .filter_map(|(id, exe)| {
                // The memory only while the window is shown; running or not is needed in any case.
                self.group_of(groups, &exe)
                    .map(|group: &ExeGroup| (id, if measure { group.private_bytes() } else { 0 }))
            })
            .collect()
    }

    /// The group of `groups` running the exe `exe`, if any.
    fn group_of<'a>(&mut self, groups: &'a [ExeGroup], exe: &Path) -> Option<&'a ExeGroup> {
        groups.iter().find(|group: &&ExeGroup| self.is_same_exe(&group.exe_path, exe))
    }

    /// Whether two exe paths are the same file, with the file ids remembered.
    fn is_same_exe(&mut self, left: &Path, right: &Path) -> bool {
        if left.as_os_str().eq_ignore_ascii_case(right.as_os_str()) {
            return true;
        }
        let left_id: Option<FileKey> = self.file_id(left);
        left_id.is_some() && left_id == self.file_id(right)
    }

    /// The file id of `path`, read once.
    fn file_id(&mut self, path: &Path) -> Option<FileKey> {
        *self.file_ids.entry(path.to_path_buf()).or_insert_with(|| file_key(path))
    }

    /// The background apps.
    fn background_apps(&self) -> Vec<App> {
        self.apps.iter().filter(|app: &&App| app.kind == AppKind::Background).cloned().collect()
    }

    /// The apps closed by GameFocus (empty when the database fails).
    fn closed(&self) -> Vec<ClosedApp> {
        self.store
            .closed()
            .inspect_err(|error: &store::StoreError| log::warn!("cannot read the closed apps: {error}"))
            .unwrap_or_default()
    }

    /// Closes the running background apps at once, remembering how to start each again.
    fn close_apps(&mut self) {
        self.report_busy(Busy::Closing);
        let groups: Vec<ExeGroup> = self.running_groups();
        let autostart: Vec<AutostartEntry> = AutostartEntry::list_all();
        // 1. The running background apps and their launch, read before they close.
        let mut targets: Vec<(App, ExeGroup, Launch)> = Vec::new();
        for app in self.background_apps() {
            let Some(group) = self.group_of(&groups, &app.exe_path).cloned() else { continue };
            let launch: Launch = LaunchInfo::read(group.root_pid)
                .ok()
                .and_then(|info: LaunchInfo| Launch::choose(&info, &autostart).ok())
                .unwrap_or_else(|| app.launch.clone());
            // What closing it frees, shown while it is closed.
            self.freed.insert(app.id, group.private_bytes());
            targets.push((app, group, launch));
        }
        // 2. Close them all at once.
        let closing: Vec<ExeGroup> = targets.iter().map(|(_, group, _)| group.clone()).collect();
        let outcomes: Vec<Result<CloseOutcome, ProcessError>> = control::close_all(&closing, CLOSE_GRACE);
        // 3. Remember the closed ones; name the others.
        let mut closed: Vec<ClosedApp> = Vec::new();
        let mut failed: Vec<String> = Vec::new();
        let mut freed: u64 = 0;
        for ((app, _, launch), outcome) in targets.into_iter().zip(outcomes) {
            match outcome {
                Ok(_) => {
                    freed = freed.saturating_add(self.freed.get(&app.id).copied().unwrap_or_default());
                    closed.push(ClosedApp { app_id: app.id, launch });
                }
                Err(error) => {
                    log::warn!("{} not closed: {error}", app.name);
                    failed.push(app.name);
                }
            }
        }
        if let Err(error) = self.store.add_closed(&closed) {
            log::error!("cannot remember the closed apps: {error}");
        }
        if !closed.is_empty() {
            self.tell(EventKind::AppsClosed { count: closed.len(), freed });
        }
        if !failed.is_empty() {
            self.tell(EventKind::NotClosed(failed.clone()));
        }
        self.notify_failures(Text::NotClosed, &failed);
        self.report_after_action();
    }

    /// Frees memory for games when the setting is on: empties the working sets of all processes but the games of the
    /// list and their launchers, flushes the file cache, then tells how much less memory is in use.
    fn free_memory(&mut self) {
        if !self.free_memory {
            return;
        }
        let spared: Vec<u32> = self.game_pids();
        let before: Option<u64> = MemoryUse::now().ok().map(|memory: MemoryUse| memory.used);
        let emptied: Result<Emptied, MemoryError> = memory::empty_working_sets(&spared);
        let flushed: Result<(), MemoryError> = memory::flush_file_cache();
        let after: Option<u64> = MemoryUse::now().ok().map(|memory: MemoryUse| memory.used);
        log::info!("memory freed for the game: {emptied:?}, file cache flushed: {flushed:?}");
        match emptied.and(flushed) {
            Ok(()) => {
                let freed: u64 = before.zip(after).map_or(0, |(before, after)| before.saturating_sub(after));
                self.tell(EventKind::MemoryFreed(freed));
            }
            Err(error) => {
                log::warn!("memory not freed: {error}");
                self.tell(EventKind::Problem(Text::ProblemFreeMemory, vec![error.reason(self.language)]));
            }
        }
    }

    /// Pauses Windows Update for games when the setting is on, unless GameFocus paused it already, or it is paused
    /// or turned off by something else; the end of the pause is remembered to resume it.
    fn pause_updates(&mut self) {
        if !self.pause_updates || self.paused_until().is_some() {
            return;
        }
        match updates::blocker() {
            Ok(Some(blocker)) => {
                log::info!("Windows Update left alone: {blocker:?}");
                self.tell(EventKind::UpdatesLeftAlone);
            }
            Ok(None) => match updates::pause() {
                Ok(until) => {
                    if let Err(error) = self.store.set_updates_paused_until(Some(&until)) {
                        log::error!("cannot remember the pause of Windows Update: {error}");
                    }
                    self.tell(EventKind::UpdatesPaused);
                }
                Err(error) => self.tell_updates_problem(Text::ProblemPauseUpdates, &error),
            },
            Err(error) => self.tell_updates_problem(Text::ProblemPauseUpdates, &error),
        }
    }

    /// Resumes Windows Update if GameFocus paused it (whatever the setting is now); a pause changed since by someone
    /// else is left as it is.
    fn resume_updates(&mut self) {
        let Some(until) = self.paused_until() else { return };
        match updates::resume(&until) {
            Ok(resumed) => {
                if resumed {
                    self.tell(EventKind::UpdatesResumed);
                } else {
                    log::info!("the pause of Windows Update was changed by someone else: left as it is");
                }
                if let Err(error) = self.store.set_updates_paused_until(None) {
                    log::error!("cannot forget the pause of Windows Update: {error}");
                }
            }
            Err(error) => self.tell_updates_problem(Text::ProblemResumeUpdates, &error),
        }
    }

    /// The end of the pause of Windows Update that GameFocus made, if it made one (`None` when the database fails).
    fn paused_until(&self) -> Option<String> {
        self.store
            .updates_paused_until()
            .inspect_err(|error: &store::StoreError| log::warn!("cannot read the pause of Windows Update: {error}"))
            .ok()
            .flatten()
    }

    /// Tells a failure to pause or resume Windows Update with the text `text`.
    fn tell_updates_problem(&self, text: Text, error: &UpdatesError) {
        log::warn!("Windows Update: {error}");
        self.tell(EventKind::Problem(text, vec![error.reason(self.language)]));
    }

    /// The running processes of the games of the list and of their launchers.
    fn game_pids(&mut self) -> Vec<u32> {
        let groups: Vec<ExeGroup> = self.running_groups();
        let mut exes: Vec<PathBuf> = Vec::new();
        for game in self.apps.iter().filter(|app: &&App| app.kind == AppKind::Game) {
            exes.push(game.exe_path.clone());
            if game.launch.origin == LaunchOrigin::User && game.launch.program != game.exe_path {
                exes.push(game.launch.program.clone());
            }
        }
        let mut pids: Vec<u32> = Vec::new();
        for exe in &exes {
            if let Some(group) = self.group_of(&groups, exe) {
                pids.extend_from_slice(&group.pids);
            }
        }
        pids
    }

    /// Starts again the apps closed by GameFocus that aren't running (Auto mode, after a game), and resumes Windows
    /// Update if GameFocus paused it.
    fn restore_apps(&mut self) {
        let closed: Vec<ClosedApp> = self.closed();
        self.start_apps(closed);
        self.resume_updates();
    }

    /// Starts every background app that isn't running: closed ones as they ran, the others as they were added.
    fn start_all(&mut self) {
        let closed: Vec<ClosedApp> = self.closed();
        let launches: Vec<ClosedApp> = self
            .background_apps()
            .into_iter()
            .map(|app: App| {
                let launch: Launch = closed
                    .iter()
                    .find(|entry: &&ClosedApp| entry.app_id == app.id)
                    .map_or(app.launch, |entry: &ClosedApp| entry.launch.clone());
                ClosedApp { app_id: app.id, launch }
            })
            .collect();
        self.start_apps(launches);
        self.resume_updates();
        // Auto mode has nothing left to restore.
        if self.mode == Mode::Auto {
            self.set_mode(Mode::Auto);
        }
    }

    /// Starts the apps of `launches` that aren't running, then forgets they were closed.
    fn start_apps(&mut self, launches: Vec<ClosedApp>) {
        self.report_busy(Busy::Starting);
        let groups: Vec<ExeGroup> = self.running_groups();
        let mut failed: Vec<String> = Vec::new();
        let mut started: usize = 0;
        for entry in &launches {
            let Some(app) = self.apps.iter().find(|app: &&App| app.id == entry.app_id).cloned() else { continue };
            // The user may have started it during the game.
            if self.group_of(&groups, &app.exe_path).is_some() {
                continue;
            }
            match entry.launch.start() {
                Ok(()) => started = started.saturating_add(1),
                Err(error) => {
                    self.tell(EventKind::NotStarted(app.name.clone(), failure(&error)));
                    failed.push(app.name);
                }
            }
        }
        if started > 0 {
            self.tell(EventKind::AppsStarted(started));
        }
        let ids: Vec<AppId> = launches.iter().map(|entry: &ClosedApp| entry.app_id).collect();
        for id in &ids {
            self.freed.remove(id);
        }
        if let Err(error) = self.store.remove_closed(&ids) {
            log::error!("cannot forget the closed apps: {error}");
        }
        self.notify_failures(Text::NotStarted, &failed);
        self.report_after_action();
    }

    /// Starts the game `id`.
    fn play(&mut self, id: AppId) {
        let Some(game) = self.apps.iter().find(|app: &&App| app.id == id).cloned() else { return };
        match game.launch.start() {
            Ok(()) => self.tell(EventKind::Launched(game.name)),
            Err(error) => {
                self.tell(EventKind::NotStarted(game.name.clone(), failure(&error)));
                self.notify_failures(Text::NotStarted, &[game.name]);
            }
        }
    }

    /// The daily update check, on a thread of its own: [`UPDATE_CHECK_DELAY`] after the start, then a day after the last
    /// answer (stored in the database); a failure is tried again an hour later. A newer version gives a notification
    /// and an event.
    fn check_updates_daily(&mut self) {
        if let Some(check) = &self.update_check {
            let Some(result) = check.result() else { return };
            self.update_check = None;
            match result {
                Ok(outcome) => {
                    if let Err(error) = self.store.set_last_update_check(unix_seconds()) {
                        log::warn!("cannot remember the update check: {error}");
                    }
                    if let Outcome::Newer { version, url } = outcome {
                        self.notifier.show(&fill(self.language.text(Text::UpdateAvailable), &[&version]));
                        self.tell(EventKind::UpdateAvailable { version, url });
                    }
                }
                Err(error) => {
                    log::info!("update check failed, trying again in an hour: {error}");
                    self.update_retry_at = Instant::now().checked_add(UPDATE_RETRY);
                }
            }
            return;
        }
        if !self.check_updates
            || self.started_at.elapsed() < UPDATE_CHECK_DELAY
            || self.update_retry_at.is_some_and(|at: Instant| Instant::now() < at)
        {
            return;
        }
        let last: Option<u64> = self
            .store
            .last_update_check()
            .inspect_err(|error: &store::StoreError| log::warn!("cannot read the last update check: {error}"))
            .ok()
            .flatten();
        if last.is_some_and(|last: u64| unix_seconds().saturating_sub(last) < UPDATE_PERIOD_SECONDS) {
            return;
        }
        self.update_retry_at = None;
        self.update_check = Some(Check::start());
    }

    /// The name of the app `id`, if it is listed.
    fn name_of(&self, id: AppId) -> Option<String> {
        self.apps.iter().find(|app: &&App| app.id == id).map(|app: &App| app.name.clone())
    }

    /// Sends the window the event `kind` (logged), waking it.
    fn tell(&self, kind: EventKind) {
        if self.outbox.events.send(Event::now(kind)).is_ok() {
            (self.wake)();
        }
    }

    /// Shows a toast naming the apps of `names` with the text `text`, when there are any.
    fn notify_failures(&self, text: Text, names: &[String]) {
        if !names.is_empty() {
            self.notifier.show(&fill(self.language.text(text), &[&names.join(", ")]));
        }
    }

    /// Reports the status after closing or starting, from a fresh look at the processes.
    fn report_after_action(&mut self) {
        let groups: Vec<ExeGroup> = self.running_groups();
        let running: Vec<(AppId, u64)> = self.running_apps(&groups);
        self.report(running, None);
    }

    /// Reports that the worker is busy with `busy`.
    fn report_busy(&mut self, busy: Busy) {
        let running: Vec<(AppId, u64)> =
            self.reported.as_ref().map(|status: &Status| status.running.clone()).unwrap_or_default();
        self.report(running, Some(busy));
    }

    /// Sends the status to the window when it changed.
    fn report(&mut self, running: Vec<(AppId, u64)>, busy: Option<Busy>) {
        let (game, restore_at): (Option<AppId>, Option<Instant>) = match self.watcher.as_ref() {
            Some(watcher) => match watcher.phase() {
                Phase::Playing { game } => (Some(game), None),
                Phase::Restoring { .. } => (None, watcher.restore_at()),
                Phase::Idle => (None, None),
            },
            None => (None, None),
        };
        let closed: Vec<AppId> = self.closed().iter().map(|entry: &ClosedApp| entry.app_id).collect();
        let memory: MemoryUse = if self.measure {
            MemoryUse::now()
                .inspect_err(|error: &ProcessError| log::warn!("cannot read the memory use: {error}"))
                .unwrap_or_default()
        } else {
            MemoryUse::default()
        };
        let freed: u64 = closed
            .iter()
            .filter_map(|id: &AppId| self.freed.get(id))
            .fold(0, |sum: u64, bytes: &u64| sum.saturating_add(*bytes));
        let status: Status = Status { running, closed, game, restore_at, busy, memory, freed };
        if self.reported.as_ref() != Some(&status) {
            self.reported = Some(status.clone());
            if self.outbox.statuses.send(status).is_ok() {
                (self.wake)();
            }
        }
    }
}

/// Seconds since 1970 now (0 if the clock is before it).
fn unix_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since: Duration| since.as_secs())
}

/// Why starting failed, as the status bar tells it.
fn failure(error: &StartError) -> StartFailure {
    match error {
        StartError::NotFound(path) => StartFailure::Missing(path.clone()),
        StartError::NoExePath => StartFailure::NoExePath,
        StartError::NoDesktop => StartFailure::NoDesktop,
        StartError::DesktopElevated => StartFailure::DesktopElevated,
        StartError::Spawn(error) => StartFailure::Refused(error.to_string()),
    }
}
