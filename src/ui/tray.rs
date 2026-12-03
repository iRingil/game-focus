//! The icon in the notification area: its color and tooltip show the state, a left click opens the window, and the menu
//! switches the mode, closes or starts the apps, and quits.

use std::sync::mpsc::{self, Receiver, Sender};

use eframe::egui;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use eframe::egui::Color32;

use crate::engine::watcher::Mode;
use crate::i18n::{Language, Text};
use crate::system::taskbar::TaskbarTheme;
use crate::ui::art;
use crate::ui::theme;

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
    /// The background apps are closed: lime.
    AppsClosed,
    /// Manual mode: gray.
    Manual,
}

impl TrayLook {
    /// The color of the emblem on a taskbar of `taskbar`'s theme: the window's palette of the same lightness (the
    /// neon on a dark taskbar, its deep variants on a light one).
    fn color(self, taskbar: TaskbarTheme) -> Color32 {
        let palette: &theme::Palette = match taskbar {
            TaskbarTheme::Dark => &theme::DARK,
            TaskbarTheme::Light => &theme::LIGHT,
        };
        match self {
            Self::Watching => palette.blue,
            Self::AppsClosed => palette.lime,
            Self::Manual => palette.gray,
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
    /// The taskbar theme the icon is drawn for.
    taskbar: TaskbarTheme,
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
        let taskbar: TaskbarTheme = TaskbarTheme::current();
        let icon: TrayIcon = TrayIconBuilder::new()
            .with_icon(image(look, taskbar)?)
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
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
            if let Some((_, command)) = ids.iter().find(|(id, _)| *id == event.id) {
                forward(&sender, &menu_ctx, *command);
            }
        })));
        Ok(Self { icon, open, auto, manual, close_all, start_all, exit, look, taskbar, commands })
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

    /// Shows `look`, drawn for a taskbar of `taskbar`'s theme, and `tooltip`.
    pub(crate) fn show(&mut self, look: TrayLook, taskbar: TaskbarTheme, tooltip: &str) {
        if (look, taskbar) != (self.look, self.taskbar) {
            match image(look, taskbar) {
                Ok(icon) => {
                    if let Err(error) = self.icon.set_icon(Some(icon)) {
                        log::warn!("cannot change the tray icon: {error}");
                    }
                    self.look = look;
                    self.taskbar = taskbar;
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

/// The tray image for `look` on a taskbar of `taskbar`'s theme.
fn image(look: TrayLook, taskbar: TaskbarTheme) -> Result<Icon, tray_icon::BadIcon> {
    let palette: art::Palette = art::Palette::single(look.color(taskbar).to_array());
    Icon::from_rgba(art::emblem(ICON_SIZE, palette), ICON_SIZE, ICON_SIZE)
}

/// Queues `command` and wakes the window so it gets handled at once.
fn forward(sender: &Sender<TrayCommand>, ctx: &egui::Context, command: TrayCommand) {
    if sender.send(command).is_ok() {
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::apca::contrast;

    /// Backgrounds of Windows 11's taskbar (with and without its transparency effects) for each theme.
    fn taskbar_grounds(taskbar: TaskbarTheme) -> [Color32; 2] {
        match taskbar {
            TaskbarTheme::Dark => [Color32::from_rgb(0x1C, 0x1C, 0x1C), Color32::from_rgb(0x2B, 0x2B, 0x2B)],
            TaskbarTheme::Light => [Color32::from_rgb(0xEE, 0xEE, 0xEE), Color32::from_rgb(0xF9, 0xF9, 0xF9)],
        }
    }

    /// Every look of the icon stands out from both taskbars (APCA Lc 45, as a small mark that must be told apart).
    #[test]
    fn the_icon_stands_out_on_both_taskbars() {
        for taskbar in [TaskbarTheme::Dark, TaskbarTheme::Light] {
            for look in [TrayLook::Watching, TrayLook::AppsClosed, TrayLook::Manual] {
                for ground in taskbar_grounds(taskbar) {
                    let lc: f64 = contrast(look.color(taskbar), ground);
                    assert!(lc >= 45.0, "{look:?} on a {taskbar:?} taskbar {ground:?}: Lc {lc:.1}");
                }
            }
        }
    }
}
