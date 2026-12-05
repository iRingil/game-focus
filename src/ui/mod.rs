//! The window: a top bar (brand, mode, actions), the state with the glowing memory bar, the two lists in sunken
//! wells, the settings dialog, and the picker of running apps.
//!
//! The close button hides the window to the tray or quits, as set; the tray's Exit always quits. The window's thread
//! also keeps the tray icon up to date, even while the window is hidden.

mod about;
pub(crate) mod art;
mod game_form;
pub(crate) mod glyphs;
mod lists;
mod picker;
mod settings;
mod state;
mod status_bar;
pub(crate) mod theme;
mod top_bar;
pub(crate) mod tray;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, Stroke, TextureHandle, Ui, Vec2};
use lists::RowKey;
use picker::Picker;

use crate::APP_NAME;
use crate::engine::apps::{App, AppId, AppKind, NewApp};
use crate::engine::event::{Event, EventKind};
use crate::engine::store::{CloseAction, Settings, Store, WindowPlace};
use crate::engine::watcher::Mode;
use crate::engine::{Busy, Command, Engine, Status};
use crate::i18n::{Language, Text, fill};
use crate::system::icons::exe_icon;
use crate::system::menu_theme;
use crate::system::sign_in::SignInTask;
use crate::system::taskbar::TaskbarTheme;
use crate::system::window_size;
use crate::ui::game_form::GameForm;
use crate::ui::tray::{Tray, TrayCommand, TrayLook};

/// How often the window redraws while it counts down or works, even without input.
const REFRESH: Duration = Duration::from_secs(1);

/// How long after its first frame was drawn a window started to the tray hides itself.
const HIDE_AFTER_FIRST_FRAME: Duration = Duration::from_millis(100);

/// How often the hiding thread looks whether the first frame was drawn.
const FIRST_FRAME_POLL: Duration = Duration::from_millis(20);

/// How long the hiding thread waits for the first frame at most.
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(10);

/// Size of app icons as read from the exe, in pixels.
const ICON_PIXELS: u32 = 32;

/// How long a moved or resized window waits before its place is stored (at most one write per this time while it
/// is dragged).
const WINDOW_SAVE_DELAY: Duration = Duration::from_secs(1);

/// Size of app icons in the lists, in points.
const ICON_SIZE: f32 = 20.0;

/// Size of the brand emblem as drawn into its texture, in pixels.
const EMBLEM_PIXELS: u32 = 64;

/// Bytes in a megabyte.
const MEGABYTE: u64 = 1024 * 1024;

/// Bytes in a gigabyte.
const GIGABYTE: u64 = 1024 * MEGABYTE;

/// The app behind the window.
pub(crate) struct GameFocusApp {
    /// The settings database.
    store: Store,
    /// The worker.
    engine: Engine,
    /// The tray icon, if it could be made.
    tray: Option<Tray>,
    /// The settings.
    settings: Settings,
    /// Both lists.
    apps: Vec<App>,
    /// The worker's latest status.
    status: Status,
    /// Whether GameFocus starts with Windows.
    starts_with_windows: bool,
    /// The picker, while open.
    picker: Option<Picker>,
    /// Whether the settings dialog is open.
    settings_open: bool,
    /// The tab the settings dialog shows.
    settings_tab: settings::SettingsTab,
    /// The emblem of About, drawn when it is first shown.
    about_logo: Option<TextureHandle>,
    /// The update check shown in About (asked there, or found by the worker's daily check).
    update: about::UpdateState,
    /// What happened, oldest first (the status bar shows the last ones).
    events: Vec<Event>,
    /// The log file, opened from the status bar.
    log_path: Option<PathBuf>,
    /// Whether the worker's end was told already.
    worker_lost: bool,
    /// Set when GameFocus must quit for good (the tray's Exit, Ctrl+C): closing the window then quits.
    quit: Arc<AtomicBool>,
    /// Set once the first frame was drawn (a window started to the tray hides itself after it).
    drawn: Arc<AtomicBool>,
    /// Whether the window is held to its minimum size (set up at the first frame, when its handle is known).
    min_size_kept: bool,
    /// App icons by exe path, loaded once (`None`: the exe has none).
    icons: HashMap<PathBuf, Option<TextureHandle>>,
    /// The brand emblem of the top bar.
    emblem: TextureHandle,
    /// The row under the pointer at the last frame.
    hovered: Option<RowKey>,
    /// A Browse button was clicked: what the exe file dialog opening after this frame's drawing is for.
    browse_for: Option<Browse>,
    /// The dialog adding a game, while open.
    game_form: Option<GameForm>,
    /// The taskbar's theme, which the tray icon's colors follow.
    taskbar: TaskbarTheme,
    /// The app being renamed and its name as edited so far.
    renaming: Option<(AppId, String)>,
    /// The app the user asked to remove, while the question is open.
    removing: Option<AppId>,
    /// Whether the window is shown.
    visibility: Visibility,
    /// Where the window is (its normal place while shown, and whether it is maximized).
    window_place: Option<WindowPlace>,
    /// The window's place and whether it is hidden, as last stored; `None` before the first store.
    saved_window: Option<(Option<WindowPlace>, bool)>,
    /// When the window's place first differed from the stored one, while that change waits to be stored.
    window_moved_at: Option<Instant>,
    /// Whether the worker was last told to measure memory.
    measuring: bool,
    /// Whether the native menus (the tray's) were last made dark; `None` before the first frame.
    menus_dark: Option<bool>,
    /// Changes of the taskbar's theme, sent by its watching thread.
    taskbar_changes: Receiver<TaskbarTheme>,
}

/// What an exe file dialog chooses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Browse {
    /// A background app, added at once.
    Background,
    /// A game's exe, for the game dialog (opening it).
    Game,
    /// A game's launcher, for the game dialog.
    Launcher,
}

/// Whether the window is shown, set where it is hidden (to the tray) or shown again; shared with the threads that
/// do so.
#[derive(Debug, Clone)]
pub(crate) struct Visibility(Arc<AtomicBool>);

impl Visibility {
    /// A window shown (`true`) or hidden at start.
    pub(crate) fn new(shown: bool) -> Self {
        Self(Arc::new(AtomicBool::new(shown)))
    }

    /// Notes that the window is shown.
    pub(crate) fn show(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Notes that the window is hidden.
    fn hide(&self) {
        self.0.store(false, Ordering::Release);
    }

    /// Whether the window is shown.
    fn is_shown(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// What [`GameFocusApp::new`] needs.
pub(crate) struct AppParts {
    /// The settings database.
    pub(crate) store: Store,
    /// The worker, already running.
    pub(crate) engine: Engine,
    /// The tray icon, if it could be made.
    pub(crate) tray: Option<Tray>,
    /// The settings.
    pub(crate) settings: Settings,
    /// Both lists.
    pub(crate) apps: Vec<App>,
    /// Whether to start hidden to the tray.
    pub(crate) in_tray: bool,
    /// Whether the window is shown, shared with whoever shows it.
    pub(crate) visibility: Visibility,
    /// Set by whoever wants GameFocus to quit for good (Ctrl+C), whatever the close button does.
    pub(crate) quit: Arc<AtomicBool>,
    /// The log file, if it could be opened.
    pub(crate) log_path: Option<PathBuf>,
    /// The window's place it was opened at, if it was stored.
    pub(crate) window_place: Option<WindowPlace>,
}

impl GameFocusApp {
    /// The app from its `parts`; started to the tray, the window hides itself right after it first shows.
    pub(crate) fn new(ctx: &egui::Context, parts: AppParts) -> Self {
        theme::apply(ctx, parts.settings.theme);
        let drawn: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));
        // Without a tray icon the window stays shown.
        if parts.in_tray && parts.tray.is_some() {
            hide_after_first_frame(ctx, Arc::clone(&drawn), parts.visibility.clone());
        }
        // A thread waits for changes of the taskbar's theme and wakes the window.
        let (taskbar_sender, taskbar_changes): (Sender<TaskbarTheme>, Receiver<TaskbarTheme>) = mpsc::channel();
        let taskbar_ctx: egui::Context = ctx.clone();
        TaskbarTheme::watch(move |theme: TaskbarTheme| {
            if taskbar_sender.send(theme).is_ok() {
                taskbar_ctx.request_repaint();
            }
        });
        let side: usize = EMBLEM_PIXELS as usize;
        let emblem: egui::ColorImage =
            egui::ColorImage::from_rgba_unmultiplied([side, side], &art::emblem(EMBLEM_PIXELS, art::BRAND));
        Self {
            store: parts.store,
            engine: parts.engine,
            tray: parts.tray,
            settings: parts.settings,
            apps: parts.apps,
            status: Status::default(),
            starts_with_windows: SignInTask::exists(),
            picker: None,
            settings_open: false,
            settings_tab: settings::SettingsTab::default(),
            about_logo: None,
            update: about::UpdateState::default(),
            events: vec![Event::now(EventKind::Started)],
            log_path: parts.log_path,
            worker_lost: false,
            quit: parts.quit,
            drawn,
            min_size_kept: false,
            icons: HashMap::new(),
            emblem: ctx.load_texture("emblem", emblem, egui::TextureOptions::LINEAR),
            hovered: None,
            browse_for: None,
            game_form: None,
            taskbar: TaskbarTheme::current(),
            renaming: None,
            removing: None,
            visibility: parts.visibility,
            window_place: parts.window_place,
            saved_window: None,
            window_moved_at: None,
            measuring: true,
            menus_dark: None,
            taskbar_changes,
        }
    }

    /// The interface language.
    pub(super) fn language(&self) -> Language {
        self.settings.language
    }

    /// The text `text` in the interface language.
    pub(super) fn text(&self, text: Text) -> &'static str {
        self.settings.language.text(text)
    }

    /// The name of the app `id`, or an empty string.
    fn name_of(&self, id: AppId) -> &str {
        self.apps.iter().find(|app: &&App| app.id == id).map_or("", |app: &App| app.name.as_str())
    }

    /// The color of the state: lime while apps are closed, else blue in Auto mode and gray in Manual mode (the tray
    /// icon's colors).
    pub(super) fn state_color(&self, ctx: &egui::Context) -> Color32 {
        let palette: &theme::Palette = theme::palette(ctx);
        match self.tray_look() {
            TrayLook::AppsClosed => palette.lime,
            TrayLook::Watching => palette.blue,
            TrayLook::Manual => palette.gray,
        }
    }

    /// The state line.
    pub(super) fn status_text(&self, now: Instant) -> String {
        let closed: String = self.status.closed.len().to_string();
        match self.status.busy {
            Some(Busy::Closing) => return self.text(Text::StatusClosing).to_owned(),
            Some(Busy::Starting) => return self.text(Text::StatusStarting).to_owned(),
            None => {}
        }
        if let Some(game) = self.status.game {
            return fill(self.text(Text::StatusPlaying), &[self.name_of(game), &closed]);
        }
        if let Some(at) = self.status.restore_at {
            let seconds: u64 = at.saturating_duration_since(now).as_secs_f32().ceil() as u64;
            return fill(self.text(Text::StatusRestoring), &[&seconds.to_string()]);
        }
        if !self.status.closed.is_empty() {
            return fill(self.text(Text::StatusClosed), &[&closed]);
        }
        match self.settings.mode {
            Mode::Auto => self.text(Text::StatusWatching).to_owned(),
            Mode::Manual => self.text(Text::StatusManual).to_owned(),
        }
    }

    /// What the tray icon shows.
    fn tray_look(&self) -> TrayLook {
        if !self.status.closed.is_empty() {
            TrayLook::AppsClosed
        } else if self.settings.mode == Mode::Auto {
            TrayLook::Watching
        } else {
            TrayLook::Manual
        }
    }

    /// `bytes` as people read it: megabytes under a gigabyte, gigabytes with one decimal above (with the language's
    /// decimal mark).
    pub(super) fn size_text(&self, bytes: u64) -> String {
        if bytes >= GIGABYTE {
            let number: String = format!("{:.1}", bytes as f64 / GIGABYTE as f64);
            format!("{} {}", number.replace('.', self.language().decimal_mark()), self.text(Text::Gigabytes))
        } else {
            format!("{} {}", bytes / MEGABYTE, self.text(Text::Megabytes))
        }
    }

    /// The memory the running background apps hold, in bytes.
    pub(super) fn background_bytes(&self) -> u64 {
        self.apps
            .iter()
            .filter(|app: &&App| app.kind == AppKind::Background)
            .filter_map(|app: &App| self.status.memory_of(app.id))
            .fold(0, u64::saturating_add)
    }

    /// Notes `event` for the status bar, keeping the recent ones.
    pub(super) fn note(&mut self, event: Event) {
        /// How many events are kept.
        const KEPT: usize = 50;
        self.events.push(event);
        let extra: usize = self.events.len().saturating_sub(KEPT);
        self.events.drain(..extra);
    }

    /// Notes the problem told by `text` with `values` in its places (logged, shown in the status bar).
    pub(super) fn problem(&mut self, text: Text, values: Vec<String>) {
        self.note(Event::now(EventKind::Problem(text, values)));
    }

    /// Saves the settings; a failure is shown.
    pub(super) fn save_settings(&mut self) {
        if let Err(error) = self.store.save_settings(&self.settings) {
            self.problem(Text::ProblemSettingsNotSaved, vec![error.to_string()]);
        }
    }

    /// Switches to `mode`.
    pub(super) fn set_mode(&mut self, mode: Mode) {
        if self.settings.mode == mode {
            return;
        }
        self.settings.mode = mode;
        self.save_settings();
        self.engine.send(Command::Mode(mode));
        if let Some(tray) = &self.tray {
            tray.set_mode(mode);
        }
    }

    /// Switches to `language`.
    pub(super) fn set_language(&mut self, language: Language) {
        self.settings.language = language;
        self.save_settings();
        self.engine.send(Command::Language(language));
        if let Some(tray) = &self.tray {
            tray.set_language(language);
        }
    }

    /// Adds `app` to its list.
    pub(super) fn add(&mut self, app: &NewApp) {
        match self.store.add_app(app) {
            Ok(added) => {
                self.apps.push(added);
                self.engine.send(Command::Apps(self.apps.clone()));
            }
            Err(error) => self.problem(Text::ProblemListNotChanged, vec![error.to_string()]),
        }
    }

    /// Removes the app `id` from its list.
    pub(super) fn remove(&mut self, id: AppId) {
        match self.store.remove_app(id) {
            Ok(()) => {
                self.apps.retain(|app: &App| app.id != id);
                self.engine.send(Command::Apps(self.apps.clone()));
            }
            Err(error) => self.problem(Text::ProblemListNotChanged, vec![error.to_string()]),
        }
    }

    /// The icon of the exe `path`, loaded at the first use.
    pub(super) fn icon(&mut self, ctx: &egui::Context, path: &Path) -> Option<TextureHandle> {
        self.icons
            .entry(path.to_path_buf())
            .or_insert_with(|| {
                exe_icon(path, ICON_PIXELS).map(|rgba: Vec<u8>| {
                    let side: usize = ICON_PIXELS as usize;
                    let image: egui::ColorImage = egui::ColorImage::from_rgba_unmultiplied([side, side], &rgba);
                    ctx.load_texture(path.display().to_string(), image, egui::TextureOptions::LINEAR)
                })
            })
            .clone()
    }

    /// Handles the commands of the tray icon.
    fn handle_tray(&mut self, ctx: &egui::Context) {
        let commands: Vec<TrayCommand> = self
            .tray
            .as_ref()
            .map(|tray: &Tray| std::iter::from_fn(|| tray.poll()).collect())
            .unwrap_or_default();
        for command in commands {
            match command {
                TrayCommand::Show => {
                    self.visibility.show();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    self.engine.send(Command::Refresh);
                }
                TrayCommand::Mode(mode) => self.set_mode(mode),
                TrayCommand::CloseAll => self.engine.send(Command::CloseAll),
                TrayCommand::StartAll => self.engine.send(Command::StartAll),
                TrayCommand::Exit => {
                    self.quit.store(true, Ordering::Release);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }
}

impl GameFocusApp {
    /// Follows the window's place while it is shown: its position and size while it is neither minimized nor
    /// maximized, and whether it is maximized.
    fn track_window(&mut self, ctx: &egui::Context) {
        if !self.visibility.is_shown() {
            return;
        }
        let (outer, inner, minimized, maximized): (Option<Rect>, Option<Rect>, bool, Option<bool>) =
            ctx.input(|input: &egui::InputState| {
                let viewport: &egui::ViewportInfo = input.viewport();
                (viewport.outer_rect, viewport.inner_rect, viewport.minimized.unwrap_or(false), viewport.maximized)
            });
        if minimized {
            return;
        }
        let maximized: bool = maximized.unwrap_or(false);
        match (outer, inner) {
            (Some(outer), Some(inner)) if !maximized => {
                self.window_place = Some(WindowPlace {
                    left: outer.min.x,
                    top: outer.min.y,
                    width: inner.width(),
                    height: inner.height(),
                    maximized: false,
                });
            }
            _ => {
                if let Some(place) = &mut self.window_place {
                    place.maximized = maximized;
                }
            }
        }
    }
}

impl GameFocusApp {
    /// Stores the window's place and whether it is hidden as they change, not only at quit: signing out or shutting
    /// down ends GameFocus without [`eframe::App::on_exit`] (winit doesn't handle `WM_ENDSESSION`). Hiding and showing
    /// are stored at once; a new place once it has waited [`WINDOW_SAVE_DELAY`].
    fn save_window(&mut self, ctx: &egui::Context) {
        let hidden: bool = !self.visibility.is_shown();
        let Some((saved_place, saved_hidden)) = self.saved_window else {
            self.store_window(self.window_place, hidden);
            return;
        };
        if hidden != saved_hidden {
            self.store_window(self.window_place, hidden);
            return;
        }
        if self.window_place == saved_place {
            self.window_moved_at = None;
            return;
        }
        let waited: Duration = self.window_moved_at.get_or_insert_with(Instant::now).elapsed();
        if waited >= WINDOW_SAVE_DELAY {
            self.store_window(self.window_place, hidden);
        } else {
            ctx.request_repaint_after(WINDOW_SAVE_DELAY.saturating_sub(waited));
        }
    }

    /// Stores the window's `place` (when known) and whether it is `hidden`; a failure is logged.
    fn store_window(&mut self, place: Option<WindowPlace>, hidden: bool) {
        self.saved_window = Some((place, hidden));
        self.window_moved_at = None;
        if let Some(place) = &place
            && let Err(error) = self.store.save_window_place(place)
        {
            log::warn!("cannot save the window's place: {error}");
        }
        if let Err(error) = self.store.save_window_hidden(hidden) {
            log::warn!("cannot save the window's state: {error}");
        }
    }
}

/// Holds the window of `frame` to its minimum size however it is resized; a failure is logged.
fn keep_min_size(frame: &eframe::Frame) {
    use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle, WindowHandle};
    let window: Option<windows::Win32::Foundation::HWND> =
        frame.window_handle().ok().and_then(|handle: WindowHandle<'_>| match handle.as_raw() {
            RawWindowHandle::Win32(win32) => Some(windows::Win32::Foundation::HWND(win32.hwnd.get() as *mut _)),
            _ => None,
        });
    match window.map(window_size::keep_min_size) {
        Some(Ok(())) => {}
        Some(Err(error)) => log::warn!("cannot hold the window to its minimum size: {error}"),
        None => log::warn!("cannot hold the window to its minimum size: no window handle"),
    }
}

/// Height of the row of buttons at the bottom of a dialog, in points: a button's.
const DIALOG_BUTTONS_HEIGHT: f32 = 36.0;

/// The row of buttons at the bottom of a dialog, laid out by `add` from the right, as tall as a button.
fn dialog_buttons(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let size: Vec2 = Vec2::new(ui.available_width(), DIALOG_BUTTONS_HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), add);
}

/// The row of a dialog that has only a Close button, labeled `label`; returns whether it was clicked.
fn dialog_close_button(ui: &mut Ui, label: &str) -> bool {
    let mut clicked: bool = false;
    dialog_buttons(ui, |ui: &mut Ui| {
        clicked = glyphs::button(ui, glyphs::Glyph::Cross, label, glyphs::Tone::Normal).clicked();
    });
    clicked
}

/// The frame of the dialogs in `palette`.
fn dialog_frame(palette: &theme::Palette) -> Frame {
    Frame::new()
        .fill(palette.surface)
        .stroke(Stroke::new(1.0, palette.line))
        .corner_radius(CornerRadius::same(theme::BIG_RADIUS))
        .inner_margin(Margin::same(24))
        .shadow(egui::Shadow { offset: [0, 10], blur: 40, spread: 0, color: Color32::from_black_alpha(palette.shadow) })
}

/// Hides the window from another thread once its first frame was drawn.
fn hide_after_first_frame(ctx: &egui::Context, drawn: Arc<AtomicBool>, visibility: Visibility) {
    let ctx: egui::Context = ctx.clone();
    let spawned: std::io::Result<std::thread::JoinHandle<()>> =
        std::thread::Builder::new().name(String::from("hide-at-start")).spawn(move || {
            let started: Instant = Instant::now();
            while !drawn.load(Ordering::Acquire) && started.elapsed() < FIRST_FRAME_TIMEOUT {
                std::thread::sleep(FIRST_FRAME_POLL);
            }
            std::thread::sleep(HIDE_AFTER_FIRST_FRAME);
            visibility.hide();
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            ctx.request_repaint();
        });
    if let Err(error) = spawned {
        log::warn!("cannot hide the window at start: {error}");
    }
}

impl eframe::App for GameFocusApp {
    /// Takes the worker's status and the tray's commands, and keeps the tray icon current; runs even while the window
    /// is hidden.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(status) = self.engine.latest_status() {
            self.status = status;
        }
        for event in self.engine.new_events() {
            // The daily check found a newer version: About shows it, the Settings button is marked.
            if let EventKind::UpdateAvailable { version, url } = &event.kind {
                self.update = about::UpdateState::Done(Ok(crate::engine::update::Outcome::Newer {
                    version: version.clone(),
                    url: url.clone(),
                }));
            }
            self.note(event);
        }
        // The worker ends only when told to, or by a bug (its panic is in the log).
        if !self.worker_lost && !self.quit.load(Ordering::Acquire) && self.engine.has_ended() {
            self.worker_lost = true;
            self.note(Event::now(EventKind::WatchingStopped));
        }
        self.handle_tray(ctx);
        if let Some(taskbar) = self.taskbar_changes.try_iter().last() {
            self.taskbar = taskbar;
        }
        let look: TrayLook = self.tray_look();
        let tooltip: String = format!("{APP_NAME}: {}", self.status_text(Instant::now()));
        if let Some(tray) = &mut self.tray {
            tray.show(look, self.taskbar, &tooltip);
        }
        // The close button hides the window to the tray when set so, unless the tray's Exit asked to quit or there is
        // no tray to bring it back.
        let closing: bool = ctx.input(|input: &egui::InputState| input.viewport().close_requested());
        let hide: bool = self.settings.close_action == CloseAction::HideToTray && self.tray.is_some();
        if closing && !self.quit.load(Ordering::Acquire) && hide {
            self.visibility.hide();
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        // The tray's menu takes the window's theme (dark or light, as set or as Windows' app theme).
        let dark: bool = ctx.theme() == egui::Theme::Dark;
        if self.menus_dark != Some(dark) {
            self.menus_dark = Some(dark);
            menu_theme::set_dark(dark);
        }
        self.track_window(ctx);
        self.save_window(ctx);
        // Memory is measured while the window is shown and not minimized.
        let minimized: bool = ctx.input(|input: &egui::InputState| input.viewport().minimized.unwrap_or(false));
        let measure: bool = self.visibility.is_shown() && !minimized;
        if measure != self.measuring {
            self.measuring = measure;
            self.engine.send(Command::Measure(measure));
        }
        if self.status.restore_at.is_some() || self.status.busy.is_some() {
            ctx.request_repaint_after(REFRESH);
        }
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.drawn.store(true, Ordering::Release);
        if !self.min_size_kept {
            self.min_size_kept = true;
            keep_min_size(frame);
        }
        let bar: Frame = Frame::new()
            .fill(theme::palette(ui.ctx()).surface)
            .inner_margin(Margin::symmetric(20, 12))
            .stroke(Stroke::new(1.0, theme::palette(ui.ctx()).line.gamma_multiply(0.6)));
        egui::Panel::top("bar")
            .frame(bar)
            .show_separator_line(false)
            .show(ui, |ui: &mut Ui| self.top_bar(ui));
        let status_bar: Frame = Frame::new()
            .fill(theme::palette(ui.ctx()).surface)
            .inner_margin(Margin::symmetric(20, 8))
            .stroke(Stroke::new(1.0, theme::palette(ui.ctx()).line.gamma_multiply(0.6)));
        egui::Panel::bottom("status bar")
            .frame(status_bar)
            .show_separator_line(false)
            .show(ui, |ui: &mut Ui| self.status_bar(ui));
        let state: Frame = Frame::new().fill(theme::palette(ui.ctx()).surface).inner_margin(Margin {
            left: 24,
            right: 24,
            top: 18,
            bottom: 22,
        });
        egui::Panel::top("state")
            .frame(state)
            .show_separator_line(false)
            .show(ui, |ui: &mut Ui| self.state(ui));
        let lists: Frame = Frame::new().fill(theme::palette(ui.ctx()).background).inner_margin(Margin::same(20));
        egui::CentralPanel::default_margins().frame(lists).show(ui, |ui: &mut Ui| {
            // Two equal halves with a gutter between them.
            let gutter: f32 = 20.0;
            let full: Rect = ui.available_rect_before_wrap();
            let half: f32 = (full.width() - gutter) / 2.0;
            let left: Rect = Rect::from_min_size(full.min, Vec2::new(half, full.height()));
            let right: Rect =
                Rect::from_min_size(egui::pos2(full.min.x + half + gutter, full.min.y), Vec2::new(half, full.height()));
            let layout: Layout = Layout::top_down(Align::Min);
            for (rect, kind) in [(left, AppKind::Background), (right, AppKind::Game)] {
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(layout), |ui: &mut Ui| {
                    self.list(ui, kind);
                });
            }
        });
        let ctx: egui::Context = ui.ctx().clone();
        self.picker_dialog(&ctx);
        self.game_form_dialog(&ctx);
        self.settings_dialog(&ctx);
        self.remove_dialog(&ctx);
        if let Some(target) = self.browse_for.take() {
            self.browse(target, frame);
        }
        about::open_links(&ctx);
    }

    fn on_exit(&mut self) {
        self.engine.stop();
        self.store_window(self.window_place, !self.visibility.is_shown());
    }
}
