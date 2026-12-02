//! GameFocus: closes chosen background programs before a game and starts them again after it.

// No console window in release builds; debug builds keep it for log output.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod control;
mod process;

/// Entry point.
fn main() {}
