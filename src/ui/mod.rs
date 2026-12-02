//! The window: a top bar (brand, mode, actions), the state with the glowing memory bar, the two lists in sunken
//! wells, the settings dialog, and the picker of running apps.
//!
//! The close button hides the window to the tray or quits, as set; the tray's Exit always quits. The window's thread
//! also keeps the tray icon up to date, even while the window is hidden.

pub(crate) mod art;
pub(crate) mod glyphs;
pub(crate) mod theme;
pub(crate) mod tray;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, TextureHandle, Ui, Vec2,
};

use crate::APP_NAME;
use crate::engine::apps::{App, AppId, AppKind, CaptureError, NewApp, display_name};
use crate::engine::store::{CloseAction, MAX_RESTORE_DELAY_SECONDS, Settings, Store};
use crate::engine::watcher::Mode;
use crate::engine::{Busy, Command, Engine, Status};
use crate::i18n::{Language, Text, fill};
use crate::system::autostart::{AutostartEntry, same_file};
use crate::system::icons::exe_icon;
use crate::system::menu_theme;
use crate::system::process::ExeGroup;
use crate::system::sign_in::SignInTask;
use crate::system::taskbar::TaskbarTheme;
use crate::ui::glyphs::{Glyph, Tone};
use crate::ui::theme::ThemeChoice;
use crate::ui::tray::{Tray, TrayCommand, TrayLook};

/// How often the window redraws while it counts down or works, even without input.
const REFRESH: Duration = Duration::from_secs(1);

/// How long after its first frame was drawn a window started to the tray hides itself (eframe shows it right after).
const HIDE_AFTER_FIRST_FRAME: Duration = Duration::from_millis(100);

/// How often the hiding thread looks whether the first frame was drawn.
const FIRST_FRAME_POLL: Duration = Duration::from_millis(20);

/// How long the hiding thread waits for the first frame at most.
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(10);

/// Size of app icons as read from the exe, in pixels (drawn smaller, sharp on high-DPI screens).
const ICON_PIXELS: u32 = 32;

/// Size of app icons in the lists, in points.
const ICON_SIZE: f32 = 20.0;

/// Size of the brand emblem as drawn into its texture, in pixels.
const EMBLEM_PIXELS: u32 = 64;

/// Size of the brand emblem in the top bar, in points.
const EMBLEM_SIZE: f32 = 26.0;

/// Height of the content of a list row, in points.
const ROW_CONTENT_HEIGHT: f32 = 30.0;

/// Height of the top bar's content, in points: the tallest control, so everything centers on one line.
const TOP_BAR_HEIGHT: f32 = 40.0;

/// Height of the memory bar, in points.
const BAR_HEIGHT: f32 = 12.0;

/// Corner radius of the memory bar, in points.
const BAR_RADIUS: u8 = 6;

/// Blur of the neon glow of the memory bar and the state dot, in points.
const GLOW_BLUR: u8 = 16;

/// Tallest the picker's list gets, in points.
const PICKER_MAX_LIST: f32 = 420.0;

/// Smallest height of the picker's list, in points.
const PICKER_MIN_LIST: f32 = 120.0;

/// Widest the picker gets, in points.
const PICKER_WIDTH: f32 = 600.0;

/// Width of the settings dialog, in points.
const SETTINGS_WIDTH: f32 = 520.0;

/// Width of the settings' controls (fields and drop-downs), so they line up, in points.
const SETTING_CONTROL_WIDTH: f32 = 200.0;

/// Bytes in a megabyte.
const MEGABYTE: u64 = 1024 * 1024;

/// Bytes in a gigabyte.
const GIGABYTE: u64 = 1024 * MEGABYTE;

/// How a legend item shows its part of the memory bar.
#[derive(Debug, Clone, Copy)]
enum Swatch {
    /// A filled square, like a filled part.
    Fill(Color32),
    /// An outlined square, like the freed part and the free track.
    Outline(Color32),
}

/// A running app offered in the picker.
#[derive(Debug, Clone)]
struct Candidate {
    /// Its processes.
    group: ExeGroup,
    /// Its name.
    name: String,
    /// The memory it holds, in bytes.
    bytes: u64,
}

/// The picker of running apps, open for one list.
#[derive(Debug)]
struct Picker {
    /// The list the picked apps go into.
    kind: AppKind,
    /// The running apps not in any list yet, heaviest first.
    candidates: Vec<Candidate>,
    /// The search text.
    search: String,
    /// The autostart entries, read once when the picker opened.
    autostart: Vec<AutostartEntry>,
    /// Whether the search field got the focus already.
    focused: bool,
}

/// A row of a list or of the picker, as drawn: the row's rect is known only after it was laid out, so hovering shows
/// at the next frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum RowKey {
    /// A row of a list.
    App(AppId),
    /// A row of the picker, by its position in the candidates.
    Candidate(usize),
}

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
    /// The last problem to show, if any.
    problem: Option<String>,
    /// Whether the tray's Exit was chosen: closing the window then quits.
    quitting: bool,
    /// Set once the first frame was drawn (a window started to the tray hides itself after it).
    drawn: Arc<AtomicBool>,
    /// App icons by exe path, loaded once (`None`: the exe has none).
    icons: HashMap<PathBuf, Option<TextureHandle>>,
    /// The brand emblem of the top bar.
    emblem: TextureHandle,
    /// The row under the pointer at the last frame.
    hovered: Option<RowKey>,
    /// A Browse button was clicked: the list whose exe file dialog opens after this frame's drawing.
    browse_for: Option<AppKind>,
    /// The taskbar's theme, which the tray icon's colors follow.
    taskbar: TaskbarTheme,
    /// The app being renamed and its name as edited so far.
    renaming: Option<(AppId, String)>,
    /// Whether the window is shown.
    visibility: Visibility,
    /// Whether the worker was last told to measure memory.
    measuring: bool,
    /// Whether the native menus (the tray's) were last made dark; `None` before the first frame.
    menus_dark: Option<bool>,
    /// Changes of the taskbar's theme, sent by its watching thread.
    taskbar_changes: Receiver<TaskbarTheme>,
}

/// Whether the window is shown, set where it is hidden (to the tray) or shown again; shared with the threads that
/// do so. egui doesn't tell a hidden window from a shown one.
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
}

impl GameFocusApp {
    /// The app from its `parts`; started to the tray, the window hides itself right after it first shows.
    pub(crate) fn new(ctx: &egui::Context, parts: AppParts) -> Self {
        theme::apply(ctx, parts.settings.theme);
        let drawn: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));
        // Without a tray icon nothing could bring a hidden window back: it stays shown then.
        if parts.in_tray && parts.tray.is_some() {
            hide_after_first_frame(ctx, Arc::clone(&drawn), parts.visibility.clone());
        }
        // The taskbar's theme changes rarely; a thread sleeps until it does and wakes the window then.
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
            problem: None,
            quitting: false,
            drawn,
            icons: HashMap::new(),
            emblem: ctx.load_texture("emblem", emblem, egui::TextureOptions::LINEAR),
            hovered: None,
            browse_for: None,
            taskbar: TaskbarTheme::current(),
            renaming: None,
            visibility: parts.visibility,
            measuring: true,
            menus_dark: None,
            taskbar_changes,
        }
    }

    /// The interface language.
    fn language(&self) -> Language {
        self.settings.language
    }

    /// The text `text` in the interface language.
    fn text(&self, text: Text) -> &'static str {
        self.settings.language.text(text)
    }

    /// The name of the app `id`, or an empty string.
    fn name_of(&self, id: AppId) -> &str {
        self.apps.iter().find(|app: &&App| app.id == id).map_or("", |app: &App| app.name.as_str())
    }

    /// The color of the state: lime while apps are closed, else blue in Auto mode and gray in Manual mode (the tray
    /// icon's colors).
    fn state_color(&self, ctx: &egui::Context) -> Color32 {
        let palette: &theme::Palette = theme::palette(ctx);
        match self.tray_look() {
            TrayLook::AppsClosed => palette.lime,
            TrayLook::Watching => palette.blue,
            TrayLook::Manual => palette.gray,
        }
    }

    /// The state line.
    fn status_text(&self, now: Instant) -> String {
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
    fn size_text(&self, bytes: u64) -> String {
        if bytes >= GIGABYTE {
            let number: String = format!("{:.1}", bytes as f64 / GIGABYTE as f64);
            format!("{} {}", number.replace('.', self.language().decimal_mark()), self.text(Text::Gigabytes))
        } else {
            format!("{} {}", bytes / MEGABYTE, self.text(Text::Megabytes))
        }
    }

    /// The memory the running background apps hold, in bytes.
    fn background_bytes(&self) -> u64 {
        self.apps
            .iter()
            .filter(|app: &&App| app.kind == AppKind::Background)
            .filter_map(|app: &App| self.status.memory_of(app.id))
            .fold(0, u64::saturating_add)
    }

    /// Saves the settings; a failure is shown.
    fn save_settings(&mut self) {
        if let Err(error) = self.store.save_settings(&self.settings) {
            self.problem = Some(error.to_string());
        }
    }

    /// Switches to `mode`.
    fn set_mode(&mut self, mode: Mode) {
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
    fn set_language(&mut self, language: Language) {
        self.settings.language = language;
        self.save_settings();
        self.engine.send(Command::Language(language));
        if let Some(tray) = &self.tray {
            tray.set_language(language);
        }
    }

    /// Adds `app` to its list.
    fn add(&mut self, app: &NewApp) {
        match self.store.add_app(app) {
            Ok(added) => {
                self.apps.push(added);
                self.engine.send(Command::Apps(self.apps.clone()));
            }
            Err(error) => self.problem = Some(error.to_string()),
        }
    }

    /// Removes the app `id` from its list.
    fn remove(&mut self, id: AppId) {
        match self.store.remove_app(id) {
            Ok(()) => {
                self.apps.retain(|app: &App| app.id != id);
                self.engine.send(Command::Apps(self.apps.clone()));
            }
            Err(error) => self.problem = Some(error.to_string()),
        }
    }

    /// Opens the picker of running apps for the list `kind`.
    fn open_picker(&mut self, kind: AppKind) {
        let own_exe: Option<PathBuf> = std::env::current_exe().ok();
        let windows: Option<PathBuf> = std::env::var_os("SystemRoot").map(PathBuf::from);
        let groups: Vec<ExeGroup> = ExeGroup::running_in_own_session().unwrap_or_default();
        let mut candidates: Vec<Candidate> = groups
            .into_iter()
            .filter(|group: &ExeGroup| !is_under(&group.exe_path, windows.as_deref()))
            .filter(|group: &ExeGroup| own_exe.as_deref().is_none_or(|own: &Path| !same_file(own, &group.exe_path)))
            .filter(|group: &ExeGroup| !self.apps.iter().any(|app: &App| same_file(&app.exe_path, &group.exe_path)))
            .map(|group: ExeGroup| Candidate {
                name: display_name(&group.exe_path),
                bytes: group.private_bytes(),
                group,
            })
            .collect();
        candidates.sort_by_key(|candidate: &Candidate| std::cmp::Reverse(candidate.bytes));
        self.picker = Some(Picker {
            kind,
            candidates,
            search: String::new(),
            autostart: AutostartEntry::list_all(),
            focused: false,
        });
    }

    /// Adds an app of the list `kind` chosen by its exe file, in a dialog owned by the window `frame` (so it stays
    /// above it; the window waits while it is open).
    fn choose_file(&mut self, kind: AppKind, frame: &eframe::Frame) {
        let picked: Option<PathBuf> = rfd::FileDialog::new().set_parent(frame).add_filter("exe", &["exe"]).pick_file();
        if let Some(exe) = picked {
            if self.apps.iter().any(|app: &App| same_file(&app.exe_path, &exe)) {
                return;
            }
            let new: NewApp = NewApp::from_file(kind, &exe, &AutostartEntry::list_all());
            self.add(&new);
        }
    }

    /// The icon of the exe `path`, loaded at the first use.
    fn icon(&mut self, ctx: &egui::Context, path: &Path) -> Option<TextureHandle> {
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
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    /// The top bar: the brand, the mode switch; on the right the actions of Manual mode and the settings. Everything
    /// is centered on one line.
    fn top_bar(&mut self, ui: &mut Ui) {
        let size: Vec2 = Vec2::new(ui.available_width(), TOP_BAR_HEIGHT);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui: &mut Ui| {
            ui.add(egui::Image::from_texture((self.emblem.id(), Vec2::splat(EMBLEM_SIZE))));
            ui.label(RichText::new(APP_NAME).font(theme::display(19.0)).color(theme::palette(ui.ctx()).text));
            ui.add_space(18.0);
            self.mode_switch(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                if glyphs::button(ui, Glyph::Gear, self.text(Text::Settings), Tone::Normal).clicked() {
                    self.settings_open = true;
                }
                if self.settings.mode == Mode::Manual {
                    ui.add_space(6.0);
                    let idle: bool = self.status.busy.is_none();
                    ui.add_enabled_ui(idle, |ui: &mut Ui| {
                        if glyphs::button(ui, Glyph::Play, self.text(Text::StartAll), Tone::Normal).clicked() {
                            self.engine.send(Command::StartAll);
                        }
                        if glyphs::button(ui, Glyph::Stop, self.text(Text::CloseAll), Tone::Lime).clicked() {
                            self.engine.send(Command::CloseAll);
                        }
                    });
                }
            });
        });
    }

    /// The segmented Auto / Manual switch.
    fn mode_switch(&mut self, ui: &mut Ui) {
        let mut mode: Mode = self.settings.mode;
        Frame::new()
            .fill(theme::palette(ui.ctx()).well)
            .stroke(Stroke::new(1.0, theme::palette(ui.ctx()).line))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::same(3))
            .show(ui, |ui: &mut Ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (option, label) in [(Mode::Auto, Text::ModeAuto), (Mode::Manual, Text::ModeManual)] {
                    let selected: bool = mode == option;
                    let text: RichText = if selected {
                        RichText::new(self.text(label)).font(theme::strong(14.5)).color(theme::palette(ui.ctx()).text)
                    } else {
                        RichText::new(self.text(label)).color(theme::palette(ui.ctx()).muted)
                    };
                    // The chosen segment stands up from the well: a raised plate with a rim.
                    let palette: &theme::Palette = theme::palette(ui.ctx());
                    let (fill, rim): (Color32, Stroke) = if selected {
                        (palette.raised, Stroke::new(1.0, palette.line))
                    } else {
                        (Color32::TRANSPARENT, Stroke::NONE)
                    };
                    let button: egui::Button<'_> = egui::Button::new(text)
                        .fill(fill)
                        .stroke(rim)
                        .corner_radius(CornerRadius::same(theme::RADIUS))
                        .min_size(Vec2::new(92.0, 28.0));
                    if ui.add(button).clicked() {
                        mode = option;
                    }
                }
            });
        self.set_mode(mode);
    }

    /// The state: a glowing dot and the state line, what the mode does, the memory bar, a problem.
    fn state(&mut self, ui: &mut Ui) {
        let color: Color32 = self.state_color(ui.ctx());
        ui.horizontal(|ui: &mut Ui| {
            let (dot, _): (Rect, egui::Response) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
            let painter: &egui::Painter = ui.painter();
            painter.add(
                theme::glow(theme::palette(ui.ctx()), color, GLOW_BLUR)
                    .as_shape(Rect::from_center_size(dot.center(), Vec2::splat(12.0)), 6),
            );
            painter.circle_filled(dot.center(), 6.0, color);
            ui.label(
                RichText::new(self.status_text(Instant::now()))
                    .font(theme::display(28.0))
                    .color(theme::palette(ui.ctx()).text),
            );
        });
        let hint: Text = match self.settings.mode {
            Mode::Auto => Text::ModeAutoHint,
            Mode::Manual => Text::ModeManualHint,
        };
        ui.label(RichText::new(self.text(hint)).color(theme::palette(ui.ctx()).muted));
        ui.add_space(18.0);
        self.memory_bar(ui);
        if let Some(problem) = self.problem.clone() {
            ui.add_space(12.0);
            Frame::new()
                .fill(theme::palette(ui.ctx()).red.gamma_multiply(0.12))
                .stroke(Stroke::new(1.0, theme::palette(ui.ctx()).red.gamma_multiply(0.6)))
                .corner_radius(CornerRadius::same(theme::RADIUS))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui: &mut Ui| {
                    ui.horizontal(|ui: &mut Ui| {
                        let text: String = fill(self.language().text(Text::Problem), &[&problem]);
                        ui.label(RichText::new(text).color(theme::palette(ui.ctx()).red));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                            if glyphs::button(ui, Glyph::Cross, self.text(Text::Dismiss), Tone::Normal).clicked() {
                                self.problem = None;
                            }
                        });
                    });
                });
        }
    }

    /// The memory bar and its legend: Windows and the other apps, the running background apps (blue, glowing), and
    /// while apps are closed what closing them freed (lime outline), then the free memory. Each part tells its name
    /// and size on hover, and the legend below names them all, as the parts may be too narrow for text.
    fn memory_bar(&self, ui: &mut Ui) {
        let palette: &theme::Palette = theme::palette(ui.ctx());
        let total: u64 = self.status.memory.total.max(1);
        let used: u64 = self.status.memory.used.min(total);
        let held: u64 = self.background_bytes().min(used);
        let other: u64 = used.saturating_sub(held);
        let freed: u64 = self.status.freed.min(total.saturating_sub(used));
        let free: u64 = total.saturating_sub(used);
        let width: f32 = ui.available_width();
        let (bar, _): (Rect, egui::Response) = ui.allocate_exact_size(Vec2::new(width, BAR_HEIGHT), Sense::hover());
        let fraction = |bytes: u64| -> f32 { bar.width() * (bytes as f64 / total as f64) as f32 };
        let radius: CornerRadius = CornerRadius::same(BAR_RADIUS);
        // 1. The parts, left to right.
        let other_end: f32 = bar.min.x + fraction(other);
        let used_end: f32 = bar.min.x + fraction(used);
        let freed_end: f32 = (used_end + fraction(freed)).min(bar.max.x);
        let span =
            |from: f32, to: f32| -> Rect { Rect::from_min_max(egui::pos2(from, bar.min.y), egui::pos2(to, bar.max.y)) };
        let painter: &egui::Painter = ui.painter();
        painter.rect_filled(bar, radius, palette.track);
        painter.rect_filled(span(bar.min.x, used_end), radius, palette.memory);
        // A part narrower than its rounded ends would read as a dot.
        let wide_enough = |part: f32| -> bool { part >= f32::from(BAR_RADIUS) * 2.0 };
        if wide_enough(used_end - other_end) {
            let part: Rect = span(other_end, used_end);
            painter.add(theme::glow(palette, palette.blue, GLOW_BLUR).as_shape(part, radius));
            painter.rect_filled(part, radius, palette.blue);
        }
        if wide_enough(freed_end - used_end) {
            let part: Rect = span(used_end, freed_end);
            painter.add(theme::glow(palette, palette.lime, GLOW_BLUR).as_shape(part, radius));
            painter.rect_stroke(part.shrink(1.0), radius, Stroke::new(2.0, palette.lime), egui::StrokeKind::Inside);
        }
        // 2. Their names and sizes on hover.
        let parts: [(Rect, Text, u64); 4] = [
            (span(bar.min.x, other_end), Text::LegendOther, other),
            (span(other_end, used_end), Text::LegendBackground, held),
            (span(used_end, freed_end), Text::LegendFreed, freed),
            (span(freed_end, bar.max.x), Text::LegendFree, free.saturating_sub(freed)),
        ];
        for (index, (rect, name, bytes)) in parts.into_iter().enumerate() {
            if rect.width() > 0.0 && bytes > 0 {
                let id: egui::Id = ui.scope_id().with(("memory part", index));
                ui.interact(rect, id, Sense::hover()).on_hover_text(format!(
                    "{}: {}",
                    self.text(name),
                    self.size_text(bytes)
                ));
            }
        }
        // 3. The legend, and the total on the right.
        ui.add_space(10.0);
        ui.horizontal(|ui: &mut Ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            self.legend_item(ui, Swatch::Fill(palette.memory), Text::LegendOther, other);
            if self.status.freed > 0 {
                self.legend_item(ui, Swatch::Outline(palette.lime), Text::LegendFreed, self.status.freed);
            } else {
                self.legend_item(ui, Swatch::Fill(palette.blue), Text::LegendBackground, held);
            }
            self.legend_item(ui, Swatch::Outline(palette.muted), Text::LegendFree, free);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                let in_use: String =
                    fill(self.text(Text::MemoryInUse), &[&self.size_text(used), &self.size_text(total)]);
                ui.label(RichText::new(in_use).font(theme::display(16.0)).color(palette.text));
            });
        });
    }

    /// One item of the memory legend: its swatch, its name and its size.
    fn legend_item(&self, ui: &mut Ui, swatch: Swatch, name: Text, bytes: u64) {
        let (rect, _): (Rect, egui::Response) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
        let corner: CornerRadius = CornerRadius::same(3);
        match swatch {
            Swatch::Fill(color) => {
                ui.painter().rect_filled(rect, corner, color);
            }
            Swatch::Outline(color) => {
                ui.painter()
                    .rect_stroke(rect.shrink(0.75), corner, Stroke::new(1.5, color), egui::StrokeKind::Inside);
            }
        }
        let palette: &theme::Palette = theme::palette(ui.ctx());
        ui.label(RichText::new(self.text(name)).color(palette.muted));
        ui.label(RichText::new(self.size_text(bytes)).font(theme::display(15.0)).color(palette.text));
        ui.add_space(14.0);
    }

    /// One list: its heading with the add buttons, and below it a sunken well with its rows (or what to do while it
    /// is empty) filling the rest of the column.
    fn list(&mut self, ui: &mut Ui, kind: AppKind) {
        let (title, empty): (Text, Text) = match kind {
            AppKind::Background => (Text::BackgroundApps, Text::NoBackgroundApps),
            AppKind::Game => (Text::Games, Text::NoGames),
        };
        let rows: Vec<App> = self.apps.iter().filter(|app: &&App| app.kind == kind).cloned().collect();
        ui.horizontal(|ui: &mut Ui| {
            ui.label(RichText::new(self.text(title)).font(theme::strong(17.0)));
            if !rows.is_empty() {
                ui.label(
                    RichText::new(rows.len().to_string())
                        .font(theme::strong(15.0))
                        .color(theme::palette(ui.ctx()).muted),
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                if glyphs::button(ui, Glyph::Folder, self.text(Text::ChooseExe), Tone::Normal).clicked() {
                    self.browse_for = Some(kind);
                }
                if glyphs::button(ui, Glyph::Plus, self.text(Text::AddRunning), Tone::Normal).clicked() {
                    self.open_picker(kind);
                }
            });
        });
        ui.add_space(8.0);
        let height: f32 = ui.available_height();
        Frame::new()
            .fill(theme::palette(ui.ctx()).well)
            .stroke(Stroke::new(1.0, theme::palette(ui.ctx()).line))
            .corner_radius(CornerRadius::same(theme::BIG_RADIUS))
            .inner_margin(Margin::same(8))
            .show(ui, |ui: &mut Ui| {
                ui.set_min_size(Vec2::new(ui.available_width(), (height - 18.0).max(0.0)));
                if rows.is_empty() {
                    ui.add_space(10.0);
                    ui.horizontal(|ui: &mut Ui| {
                        ui.add_space(8.0);
                        ui.label(RichText::new(self.text(empty)).color(theme::palette(ui.ctx()).muted));
                    });
                    return;
                }
                egui::ScrollArea::vertical()
                    .id_salt(kind.key())
                    .auto_shrink([false, false])
                    .show(ui, |ui: &mut Ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        for app in &rows {
                            self.app_row(ui, app);
                        }
                    });
            });
    }

    /// One row of a list: icon, name, and on the right what it does now (memory, closed, not running) and its
    /// buttons; the remove cross shows on hover and keeps its place while hidden.
    fn app_row(&mut self, ui: &mut Ui, app: &App) {
        let key: RowKey = RowKey::App(app.id);
        let hovered: bool = self.hovered == Some(key);
        let icon: Option<TextureHandle> = self.icon(ui.ctx(), &app.exe_path);
        let response: egui::InnerResponse<()> = row_frame(theme::palette(ui.ctx()), hovered).show(ui, |ui: &mut Ui| {
            let size: Vec2 = Vec2::new(ui.available_width(), ROW_CONTENT_HEIGHT);
            ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui: &mut Ui| {
                icon_image(ui, icon.as_ref(), &app.name);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                    // 1. Play, at the right edge, for a game that is not running.
                    let running: Option<u64> = self.status.memory_of(app.id);
                    if app.kind == AppKind::Game
                        && running.is_none()
                        && glyphs::button(ui, Glyph::Play, self.text(Text::Play), Tone::Blue).clicked()
                    {
                        self.engine.send(Command::Play(app.id));
                    }
                    // 2. Remove and rename, shown on hover, their places kept while hidden.
                    if row_action(ui, hovered, Glyph::Cross, true).on_hover_text(self.text(Text::RemoveHint)).clicked()
                    {
                        self.remove(app.id);
                    }
                    let renaming: bool = self.renaming.as_ref().is_some_and(|(id, _)| *id == app.id);
                    let pencil: egui::Response = row_action(ui, hovered && !renaming, Glyph::Pencil, false)
                        .on_hover_text(self.text(Text::RenameHint));
                    if pencil.clicked() {
                        self.renaming = Some((app.id, app.name.clone()));
                    }
                    // 3. What the app does now.
                    if self.status.closed.contains(&app.id) {
                        chip(ui, self.text(Text::ClosedByUs), theme::palette(ui.ctx()).amber);
                    } else if let Some(bytes) = running {
                        let color: Color32 = if app.kind == AppKind::Game {
                            theme::palette(ui.ctx()).lime
                        } else {
                            theme::palette(ui.ctx()).text
                        };
                        ui.label(RichText::new(self.size_text(bytes)).font(theme::display(15.5)).color(color));
                    } else if app.kind == AppKind::Background {
                        // A game that doesn't run shows Play instead: the name gets the room.
                        ui.label(RichText::new(self.text(Text::NotRunning)).color(theme::palette(ui.ctx()).muted));
                    }
                    // 4. The name, or its edit field while renaming.
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui: &mut Ui| {
                        if renaming {
                            self.rename_field(ui, app.id);
                        } else {
                            ui.add(egui::Label::new(RichText::new(&app.name).font(theme::strong(14.5))).truncate())
                                .on_hover_text(app.exe_path.display().to_string());
                        }
                    });
                });
            });
        });
        self.track_hover(ui, key, response.response.rect);
    }

    /// The edit field of the name of the app `id` being renamed: Enter (or clicking elsewhere) saves a non-empty name,
    /// Esc cancels.
    fn rename_field(&mut self, ui: &mut Ui, id: AppId) {
        let Some((_, text)) = &mut self.renaming else { return };
        let field: egui::Response =
            ui.add(egui::TextEdit::singleline(text).font(theme::strong(14.5)).desired_width(ui.available_width()));
        if !field.has_focus() && !field.lost_focus() {
            field.request_focus();
        }
        let cancelled: bool = ui.input(|input: &egui::InputState| input.key_pressed(egui::Key::Escape));
        if cancelled {
            self.renaming = None;
        } else if field.lost_focus() {
            let name: String = text.trim().to_owned();
            self.renaming = None;
            if !name.is_empty() {
                match self.store.rename_app(id, &name) {
                    Ok(()) => {
                        if let Some(app) = self.apps.iter_mut().find(|app: &&mut App| app.id == id) {
                            app.name = name;
                        }
                        self.engine.send(Command::Apps(self.apps.clone()));
                    }
                    Err(error) => self.problem = Some(error.to_string()),
                }
            }
        }
    }

    /// Remembers whether the pointer is over the row `key` drawn in `rect`.
    fn track_hover(&mut self, ui: &Ui, key: RowKey, rect: Rect) {
        if ui.rect_contains_pointer(rect) {
            if self.hovered != Some(key) {
                self.hovered = Some(key);
                ui.ctx().request_repaint();
            }
        } else if self.hovered == Some(key) {
            self.hovered = None;
            ui.ctx().request_repaint();
        }
    }

    /// The settings dialog, while open: one setting per row, its control on the right, an info mark at the end.
    fn settings_dialog(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut close: bool = false;
        let width: f32 = SETTINGS_WIDTH.min(ctx.content_rect().width() - 80.0);
        let response: egui::ModalResponse<()> = egui::Modal::new(egui::Id::unique("settings"))
            .frame(dialog_frame(theme::palette(ctx)))
            .show(ctx, |ui: &mut Ui| {
                ui.set_width(width);
                ui.label(RichText::new(self.text(Text::Settings)).font(theme::strong(19.0)));
                ui.add_space(16.0);
                // 0. Theme.
                self.setting_row(ui, Text::Theme, Text::ThemeInfo, |app: &mut Self, ui: &mut Ui| {
                    let mut choice: ThemeChoice = app.settings.theme;
                    let label = |choice: ThemeChoice| -> &'static str {
                        match choice {
                            ThemeChoice::Auto => app.text(Text::ThemeAuto),
                            ThemeChoice::Dark => app.text(Text::ThemeDark),
                            ThemeChoice::Light => app.text(Text::ThemeLight),
                        }
                    };
                    egui::ComboBox::from_id_salt("theme")
                        .width(SETTING_CONTROL_WIDTH)
                        .selected_text(label(choice))
                        .show_ui(ui, |ui: &mut Ui| {
                            for option in ThemeChoice::ALL {
                                ui.selectable_value(&mut choice, option, label(option));
                            }
                        });
                    if choice != app.settings.theme {
                        app.settings.theme = choice;
                        app.save_settings();
                        theme::set_choice(ui.ctx(), choice);
                    }
                });
                // 1. Restore delay.
                self.setting_row(ui, Text::RestoreDelay, Text::RestoreDelayInfo, |app: &mut Self, ui: &mut Ui| {
                    let mut seconds: u64 = app.settings.restore_delay.as_secs();
                    let suffix: String = format!(" {}", app.text(Text::Seconds));
                    let delay: egui::DragValue<'_> =
                        egui::DragValue::new(&mut seconds).range(0..=MAX_RESTORE_DELAY_SECONDS).suffix(suffix);
                    if ui.add_sized(Vec2::new(SETTING_CONTROL_WIDTH, 30.0), delay).changed() {
                        app.settings.restore_delay = Duration::from_secs(seconds);
                        app.save_settings();
                        app.engine.send(Command::RestoreDelay(app.settings.restore_delay));
                    }
                });
                // 2. Language.
                self.setting_row(ui, Text::Language, Text::LanguageInfo, |app: &mut Self, ui: &mut Ui| {
                    let mut language: Language = app.settings.language;
                    egui::ComboBox::from_id_salt("language")
                        .width(SETTING_CONTROL_WIDTH)
                        .selected_text(language.native_name())
                        .show_ui(ui, |ui: &mut Ui| {
                            for option in Language::ALL {
                                ui.selectable_value(&mut language, option, option.native_name());
                            }
                        });
                    if language != app.settings.language {
                        app.set_language(language);
                    }
                });
                // 3. Start with Windows.
                self.setting_row(
                    ui,
                    Text::StartWithWindows,
                    Text::StartWithWindowsHint,
                    |app: &mut Self, ui: &mut Ui| {
                        let mut starts: bool = app.starts_with_windows;
                        if glyphs::switch(ui, &mut starts).changed() {
                            match SignInTask::set(starts) {
                                Ok(()) => app.starts_with_windows = starts,
                                Err(error) => app.problem = Some(error.to_string()),
                            }
                        }
                    },
                );
                // 4. What the close button does.
                self.setting_row(ui, Text::CloseButton, Text::CloseButtonInfo, |app: &mut Self, ui: &mut Ui| {
                    let mut action: CloseAction = app.settings.close_action;
                    let label = |action: CloseAction| -> &'static str {
                        match action {
                            CloseAction::HideToTray => app.text(Text::CloseHides),
                            CloseAction::Quit => app.text(Text::CloseQuits),
                        }
                    };
                    egui::ComboBox::from_id_salt("close-action")
                        .width(SETTING_CONTROL_WIDTH)
                        .selected_text(label(action))
                        .show_ui(ui, |ui: &mut Ui| {
                            for option in [CloseAction::HideToTray, CloseAction::Quit] {
                                ui.selectable_value(&mut action, option, label(option));
                            }
                        });
                    if action != app.settings.close_action {
                        app.settings.close_action = action;
                        app.save_settings();
                    }
                });
                ui.add_space(14.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                    if glyphs::button(ui, Glyph::Cross, self.text(Text::Close), Tone::Normal).clicked() {
                        close = true;
                    }
                });
            });
        if close || response.should_close() {
            self.settings_open = false;
        }
    }

    /// One row of the settings: `label` on the left, the control `control` draws on the right, then the info mark
    /// showing `info`.
    fn setting_row(&mut self, ui: &mut Ui, label: Text, info: Text, control: impl FnOnce(&mut Self, &mut Ui)) {
        let size: Vec2 = Vec2::new(ui.available_width(), 40.0);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui: &mut Ui| {
            ui.label(RichText::new(self.text(label)).color(theme::palette(ui.ctx()).text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                glyphs::info(ui, self.text(info));
                ui.add_space(4.0);
                control(self, ui);
            });
        });
        let rule: f32 = ui.cursor().top();
        let left: f32 = ui.min_rect().left();
        let right: f32 = left + ui.available_width();
        ui.painter()
            .hline(left..=right, rule, Stroke::new(1.0, theme::palette(ui.ctx()).line.gamma_multiply(0.5)));
        ui.add_space(2.0);
    }

    /// The picker of running apps, while open.
    fn picker_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut picker) = self.picker.take() else { return };
        let title: Text = match picker.kind {
            AppKind::Background => Text::PickBackground,
            AppKind::Game => Text::PickGame,
        };
        let screen: Rect = ctx.content_rect();
        let width: f32 = PICKER_WIDTH.min(screen.width() - 80.0).max(200.0);
        let list_height: f32 = (screen.height() - 260.0).clamp(PICKER_MIN_LIST, PICKER_MAX_LIST);
        let mut picked: Option<usize> = None;
        let mut close: bool = false;
        let response: egui::ModalResponse<()> = egui::Modal::new(egui::Id::unique("picker"))
            .frame(dialog_frame(theme::palette(ctx)))
            .show(ctx, |ui: &mut Ui| {
                ui.set_width(width);
                ui.label(RichText::new(self.text(title)).font(theme::strong(19.0)));
                ui.label(RichText::new(self.text(Text::PickerHint)).color(theme::palette(ui.ctx()).muted));
                ui.add_space(10.0);
                let search: egui::Response = ui.add(
                    egui::TextEdit::singleline(&mut picker.search)
                        .hint_text(self.text(Text::Search))
                        .desired_width(f32::INFINITY)
                        .margin(Margin::symmetric(10, 7)),
                );
                if !std::mem::replace(&mut picker.focused, true) {
                    search.request_focus();
                }
                ui.add_space(10.0);
                let needle: String = picker.search.to_lowercase();
                let shown: Vec<usize> = picker
                    .candidates
                    .iter()
                    .enumerate()
                    .filter(|(_, candidate)| {
                        needle.is_empty()
                            || candidate.name.to_lowercase().contains(&needle)
                            || candidate.group.exe_path.to_string_lossy().to_lowercase().contains(&needle)
                    })
                    .map(|(index, _)| index)
                    .collect();
                egui::ScrollArea::vertical()
                    .min_scrolled_height(list_height)
                    .max_height(list_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui: &mut Ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        if shown.is_empty() {
                            ui.label(
                                RichText::new(self.text(Text::NothingFound)).color(theme::palette(ui.ctx()).muted),
                            );
                        }
                        for index in shown {
                            let Some(candidate) = picker.candidates.get(index).cloned() else { continue };
                            if self.candidate_row(ui, index, &candidate) {
                                picked = Some(index);
                            }
                        }
                    });
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                    if glyphs::button(ui, Glyph::Cross, self.text(Text::Close), Tone::Normal).clicked() {
                        close = true;
                    }
                });
            });
        if response.should_close() {
            close = true;
        }
        if let Some(index) = picked
            && index < picker.candidates.len()
        {
            let candidate: Candidate = picker.candidates.remove(index);
            let added: Result<NewApp, CaptureError> =
                NewApp::from_running(picker.kind, &candidate.group, &picker.autostart);
            // One game is picked at a time; background apps are picked one after another.
            if picker.kind == AppKind::Game {
                close = true;
            }
            match added {
                Ok(app) => {
                    self.add(&app);
                    // Ready for the next one: the search starts over, with the focus in it.
                    picker.search.clear();
                    picker.focused = false;
                }
                Err(error) => self.problem = Some(format!("{}: {error}", candidate.name)),
            }
        }
        if !close {
            self.picker = Some(picker);
        }
    }

    /// One row of the picker: icon, name, path, memory; the whole row adds the app. Returns whether it was clicked.
    fn candidate_row(&mut self, ui: &mut Ui, index: usize, candidate: &Candidate) -> bool {
        let key: RowKey = RowKey::Candidate(index);
        let hovered: bool = self.hovered == Some(key);
        let icon: Option<TextureHandle> = self.icon(ui.ctx(), &candidate.group.exe_path);
        let response: egui::InnerResponse<()> = row_frame(theme::palette(ui.ctx()), hovered).show(ui, |ui: &mut Ui| {
            ui.horizontal(|ui: &mut Ui| {
                icon_image(ui, icon.as_ref(), &candidate.name);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                    // A plus at the right end while hovered: the row adds the app.
                    let (slot, _): (Rect, egui::Response) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                    if hovered {
                        glyphs::paint(ui.painter(), slot.center(), Glyph::Plus, theme::palette(ui.ctx()).lime);
                    }
                    ui.label(RichText::new(self.size_text(candidate.bytes)).font(theme::display(15.5)));
                    ui.with_layout(Layout::top_down(Align::Min), |ui: &mut Ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add(egui::Label::new(RichText::new(&candidate.name).font(theme::strong(14.5))).truncate());
                        let path: String = candidate.group.exe_path.display().to_string();
                        ui.add(
                            egui::Label::new(RichText::new(path).small().color(theme::palette(ui.ctx()).muted))
                                .truncate(),
                        );
                    });
                });
            });
        });
        let rect: Rect = response.response.rect;
        self.track_hover(ui, key, rect);
        let clicked: bool = ui.interact(rect, ui.scope_id().with(("candidate", index)), Sense::click()).clicked();
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        clicked
    }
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

/// The frame of a row in `palette`: raised, lighter and rimmed while hovered.
fn row_frame(palette: &theme::Palette, hovered: bool) -> Frame {
    let (fill, rim): (Color32, Color32) =
        if hovered { (palette.hover, palette.line) } else { (palette.raised, Color32::TRANSPARENT) };
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, rim))
        .corner_radius(CornerRadius::same(theme::RADIUS))
        .inner_margin(Margin::symmetric(12, 6))
}

/// A small action of a row (`glyph`: remove, rename), shown while `shown`, its place kept while hidden; a
/// `destructive` one turns red under the pointer.
fn row_action(ui: &mut Ui, shown: bool, glyph: Glyph, destructive: bool) -> egui::Response {
    let palette: &theme::Palette = theme::palette(ui.ctx());
    let sense: Sense = if shown { Sense::click() } else { Sense::hover() };
    let (rect, response): (Rect, egui::Response) = ui.allocate_exact_size(Vec2::splat(24.0), sense);
    if shown {
        let accent: Color32 = if destructive { palette.red } else { palette.blue };
        let color: Color32 = if response.hovered() { accent } else { palette.muted };
        if response.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(6), accent.gamma_multiply(0.15));
        }
        glyphs::paint(ui.painter(), rect.center(), glyph, color);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// An app icon, or (when the exe has none) the first letter of the app's `name` in a square of the icon's size.
fn icon_image(ui: &mut Ui, icon: Option<&TextureHandle>, name: &str) {
    match icon {
        Some(texture) => {
            ui.add(egui::Image::from_texture((texture.id(), Vec2::splat(ICON_SIZE))));
        }
        None => {
            let (rect, _): (Rect, egui::Response) = ui.allocate_exact_size(Vec2::splat(ICON_SIZE), Sense::hover());
            ui.painter().rect_filled(rect, CornerRadius::same(5), theme::palette(ui.ctx()).memory);
            let letter: String =
                name.chars().next().map(|first: char| first.to_uppercase().collect()).unwrap_or_default();
            glyphs::centered_text(ui.painter(), rect, letter, theme::strong(12.0), theme::palette(ui.ctx()).text);
        }
    }
}

/// A small colored label with a tinted background.
fn chip(ui: &mut Ui, text: &str, color: Color32) {
    Frame::new()
        .fill(color.gamma_multiply(0.14))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.5)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(9, 2))
        .show(ui, |ui: &mut Ui| {
            ui.label(RichText::new(text).color(color).small());
        });
}

/// Hides the window once eframe has shown it: eframe makes it visible after painting the first frame, whatever it was
/// told during that frame, and draws no further frame by itself; a command from another thread with a repaint gets
/// through, as the tray's and a second start's do.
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

/// Whether `path` lies in the folder `folder` (ignoring case).
fn is_under(path: &Path, folder: Option<&Path>) -> bool {
    folder.is_some_and(|folder: &Path| {
        let folder: String = folder.to_string_lossy().to_lowercase();
        path.to_string_lossy().to_lowercase().starts_with(&format!("{}\\", folder.trim_end_matches('\\')))
    })
}

impl eframe::App for GameFocusApp {
    /// Takes the worker's status and the tray's commands, and keeps the tray icon current; runs even while the window
    /// is hidden.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(status) = self.engine.latest_status() {
            self.status = status;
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
        if closing && !self.quitting && hide {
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
        // Memory is measured only while someone can see it: the window shown and not minimized.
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
        let bar: Frame = Frame::new()
            .fill(theme::palette(ui.ctx()).surface)
            .inner_margin(Margin::symmetric(20, 12))
            .stroke(Stroke::new(1.0, theme::palette(ui.ctx()).line.gamma_multiply(0.6)));
        egui::Panel::top("bar")
            .frame(bar)
            .show_separator_line(false)
            .show(ui, |ui: &mut Ui| self.top_bar(ui));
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
            ui.scope_builder(egui::UiBuilder::new().max_rect(left).layout(layout), |ui: &mut Ui| {
                self.list(ui, AppKind::Background);
            });
            ui.scope_builder(egui::UiBuilder::new().max_rect(right).layout(layout), |ui: &mut Ui| {
                self.list(ui, AppKind::Game);
            });
        });
        let ctx: egui::Context = ui.ctx().clone();
        self.picker_dialog(&ctx);
        self.settings_dialog(&ctx);
        if let Some(kind) = self.browse_for.take() {
            self.choose_file(kind, frame);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.engine.stop();
    }
}
