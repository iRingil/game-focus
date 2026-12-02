//! Windows itself: processes and how they were started, closing and starting apps, autostart entries, icons,
//! notifications, the sign-in task, the single instance, the taskbar's and the menus' theme.

pub(crate) mod autostart;
pub(crate) mod com;
pub(crate) mod control;
pub(crate) mod icons;
pub(crate) mod menu_theme;
pub(crate) mod notify;
pub(crate) mod process;
pub(crate) mod sign_in;
pub(crate) mod single_instance;
pub(crate) mod taskbar;
