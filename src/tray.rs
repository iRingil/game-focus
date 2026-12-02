//! The icon in the notification area: its color and tooltip show the state, a left click opens the window, and the menu
//! switches the mode, closes or starts the apps, and quits.

use std::sync::mpsc::{self, Receiver, Sender};

use eframe::egui;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::art;
use crate::i18n::{Language, Text};
use crate::watcher::Mode;

/// Size of the tray icon image, in pixels (Windows scales it to the tray).
const ICON_SIZE: u32 = 32;

/// What the user asked for through the tray icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrayCommand {
    /// Show the window.
    Show,
    /// Switch to this mode.
    Mode(Mode),
    /// Close the background apps.
    CloseAll,
    /// Start the background apps.
    StartAll,
    /// Quit GameFocus.
    Exit,
}

/// What the icon shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrayLook {
    /// Auto mode, waiting for a game: blue.
    Watching,
    /// The background apps are closed: green.
    AppsClosed,
    /// Manual mode: gray.
    Manual,
}

impl TrayLook {
    /// The color of the reticle.
    fn color(self) -> [u8; 4] {
        match self {
            Self::Watching => art::BLUE,
            Self::AppsClosed => art::GREEN,
            Self::Manual => art::GRAY,
        }
    }
}

/// A failure to create the tray icon.
#[derive(Debug, thiserror::Error)]
pub(crate) enum TrayError {
    /// The icon image is unusable.
    #[error("tray icon image: {0}")]
    Image(#[from] tray_icon::BadIcon),
    /// The menu could not be built.
    #[error("tray menu: {0}")]
    Menu(#[from] tray_icon::menu::Error),
    /// Windows refused the icon.
    #[error("tray icon: {0}")]
    Icon(#[from] tray_icon::Error),
}

/// The tray icon; removed from the tray when dropped.
pub(crate) struct Tray {
    /// The icon in the tray.
    icon: TrayIcon,
    /// Menu item: open the window.
    open: MenuItem,
    /// Menu item: Auto mode.
    auto: CheckMenuItem,
    /// Menu item: Manual mode.
    manual: CheckMenuItem,
    /// Menu item: close the apps.
    close_all: MenuItem,
    /// Menu item: start the apps.
    start_all: MenuItem,
    /// Menu item: quit.
    exit: MenuItem,
    /// What the icon shows now.
    look: TrayLook,
    /// Commands from the icon and its menu, sent by the event handlers.
    commands: Receiver<TrayCommand>,
}

impl std::fmt::Debug for Tray {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Tray").field("look", &self.look).finish_non_exhaustive()
    }
}

impl Tray {
    /// Puts the icon into the tray; clicks wake `ctx`, so they are handled even while the window is hidden. Must run on
    /// the thread of the window's event loop.
    ///
    /// # Errors
    ///
    /// Fails when the image, the menu or the icon cannot be created.
    pub(crate) fn new(ctx: &egui::Context, language: Language, mode: Mode) -> Result<Self, TrayError> {
        let open: MenuItem = MenuItem::new(language.text(Text::TrayOpen), true, None);
        let auto: CheckMenuItem = CheckMenuItem::new(language.text(Text::ModeAuto), true, mode == Mode::Auto, None);
        let manual: CheckMenuItem =
            CheckMenuItem::new(language.text(Text::ModeManual), true, mode == Mode::Manual, None);
        let close_all: MenuItem = MenuItem::new(language.text(Text::CloseAll), true, None);
        let start_all: MenuItem = MenuItem::new(language.text(Text::StartAll), true, None);
        let exit: MenuItem = MenuItem::new(language.text(Text::TrayExit), true, None);
        let menu: Menu = Menu::with_items(&[
            &open,
            &PredefinedMenuItem::separator(),
            &auto,
            &manual,
            &PredefinedMenuItem::separator(),
            &close_all,
            &start_all,
            &PredefinedMenuItem::separator(),
            &exit,
        ])?;
        let look: TrayLook = if mode == Mode::Auto { TrayLook::Watching } else { TrayLook::Manual };
        let icon: TrayIcon = TrayIconBuilder::new()
            .with_icon(image(look)?)
            .with_tooltip(crate::APP_NAME)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()?;

        let (sender, commands): (Sender<TrayCommand>, Receiver<TrayCommand>) = mpsc::channel();
        let click_sender: Sender<TrayCommand> = sender.clone();
        let click_ctx: egui::Context = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                forward(&click_sender, &click_ctx, TrayCommand::Show);
            }
        }));
        let ids: [(MenuId, TrayCommand); 6] = [
            (open.id().clone(), TrayCommand::Show),
            (auto.id().clone(), TrayCommand::Mode(Mode::Auto)),
            (manual.id().clone(), TrayCommand::Mode(Mode::Manual)),
            (close_all.id().clone(), TrayCommand::CloseAll),
            (start_all.id().clone(), TrayCommand::StartAll),
            (exit.id().clone(), TrayCommand::Exit),
        ];
        let menu_ctx: egui::Context = ctx.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if let Some((_, command)) = ids.iter().find(|(id, _)| *id == event.id) {
                forward(&sender, &menu_ctx, *command);
            }
        }));
        Ok(Self { icon, open, auto, manual, close_all, start_all, exit, look, commands })
    }

    /// Relabels the menu in `language`.
    pub(crate) fn set_language(&self, language: Language) {
        self.open.set_text(language.text(Text::TrayOpen));
        self.auto.set_text(language.text(Text::ModeAuto));
        self.manual.set_text(language.text(Text::ModeManual));
        self.close_all.set_text(language.text(Text::CloseAll));
        self.start_all.set_text(language.text(Text::StartAll));
        self.exit.set_text(language.text(Text::TrayExit));
    }

    /// Shows `mode` in the menu: its item checked, the buttons of Manual mode enabled only there.
    pub(crate) fn set_mode(&self, mode: Mode) {
        self.auto.set_checked(mode == Mode::Auto);
        self.manual.set_checked(mode == Mode::Manual);
        self.close_all.set_enabled(mode == Mode::Manual);
        self.start_all.set_enabled(mode == Mode::Manual);
    }

    /// Shows `look` and `tooltip`.
    pub(crate) fn show(&mut self, look: TrayLook, tooltip: &str) {
        if look != self.look {
            match image(look) {
                Ok(icon) => {
                    if let Err(error) = self.icon.set_icon(Some(icon)) {
                        log::warn!("cannot change the tray icon: {error}");
                    }
                    self.look = look;
                }
                Err(error) => log::warn!("cannot draw the tray icon: {error}"),
            }
        }
        if let Err(error) = self.icon.set_tooltip(Some(tooltip)) {
            log::warn!("cannot change the tray tooltip: {error}");
        }
    }

    /// The next command from the tray, if any.
    pub(crate) fn poll(&self) -> Option<TrayCommand> {
        self.commands.try_recv().ok()
    }
}

/// The tray image for `look`.
fn image(look: TrayLook) -> Result<Icon, tray_icon::BadIcon> {
    Icon::from_rgba(art::emblem(ICON_SIZE, art::Palette::single(look.color())), ICON_SIZE, ICON_SIZE)
}

/// Queues `command` and wakes the window so it gets handled at once.
fn forward(sender: &Sender<TrayCommand>, ctx: &egui::Context, command: TrayCommand) {
    if sender.send(command).is_ok() {
        ctx.request_repaint();
    }
}
