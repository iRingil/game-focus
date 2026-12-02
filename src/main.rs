//! GameFocus: closes chosen background programs before a game and starts them again after it.

// No console window in release builds; debug builds keep it for log output.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod apps;
mod autostart;
mod control;
mod engine;
mod i18n;
mod notify;
mod process;
mod store;
mod watcher;

/// The product name: what users and Windows see (window, tray, notifications, data folder, autostart task).
pub(crate) const APP_NAME: &str = "GameFocus";

/// Entry point.
fn main() {}
