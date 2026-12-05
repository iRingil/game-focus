//! Windows itself: the accounts, processes and how they were started, closing and starting apps, autostart entries,
//! icons, notifications, the log, freeing memory and pausing updates for a game, opening a file, the sign-in task, the
//! single instance, the screen's work area, the taskbar's and the menus' theme, the window's minimum size, UTF-16 text.

pub(crate) mod account;
pub(crate) mod autostart;
pub(crate) mod com;
pub(crate) mod control;
pub(crate) mod icons;
pub(crate) mod log_file;
pub(crate) mod memory;
pub(crate) mod menu_theme;
pub(crate) mod notify;
pub(crate) mod process;
pub(crate) mod screen;
pub(crate) mod shell;
pub(crate) mod sign_in;
pub(crate) mod single_instance;
pub(crate) mod taskbar;
pub(crate) mod updates;
pub(crate) mod wide;
pub(crate) mod window_size;
