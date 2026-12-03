//! GameFocus: while a game runs, closes chosen background apps to free memory, and starts them again after it.
//!
//! Usage: `GameFocus [--tray]`; with `--tray` (as the sign-in task starts it) the window starts hidden to the tray.

// No console window in release builds; debug builds keep it for log output.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod i18n;
mod system;
mod ui;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::anyhow;
use eframe::egui;

use crate::engine::store::{Settings, Store};
use crate::engine::{Engine, EngineSetup, apps};
use crate::system::single_instance::{Claim, FirstInstance};
use crate::system::{log_file, sign_in};
use crate::ui::{AppParts, GameFocusApp, Visibility};
use crate::ui::{art, tray};

/// The product name: what users and Windows see (window, tray, notifications, data folder, autostart task).
pub(crate) const APP_NAME: &str = "GameFocus";

/// Inner size of the window, logical points.
const WINDOW_SIZE: [f32; 2] = [960.0, 720.0];

/// Smallest inner size of the window, logical points: the widest line in Russian fits (a list's heading with Add…
/// and Browse…, ≈ 920 pt; the top bar and the memory legend need less), and a list still shows three rows.
const MIN_WINDOW_SIZE: [f32; 2] = [960.0, 600.0];

/// Size of the window icon, in pixels.
const WINDOW_ICON_SIZE: u32 = 64;

/// Has the DLLs loaded later come from System32 only, not from the exe's folder: GameFocus runs as administrator. The
/// DLLs the exe imports get the same rule from the linker (`build.rs`).
fn load_dlls_from_system32() {
    // SAFETY: no preconditions; it only changes where this process looks for DLLs.
    if let Err(error) = unsafe {
        windows::Win32::System::LibraryLoader::SetDefaultDllDirectories(
            windows::Win32::System::LibraryLoader::LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    } {
        log::warn!("cannot restrict where DLLs are loaded from: {error}");
    }
}

/// Program entry point.
fn main() -> anyhow::Result<()> {
    // 0. The data folder (settings, log) and the log, before anything that may go wrong.
    let store_path: PathBuf = Store::default_path()?;
    let log_path: Option<PathBuf> = store_path.parent().and_then(log_file::start);
    load_dlls_from_system32();
    let in_tray: bool = std::env::args().skip(1).any(|arg: String| arg == sign_in::TRAY_OPTION);
    // 1. One GameFocus per session: a second start shows the running window instead.
    let first: Option<FirstInstance> = match Claim::take() {
        Ok(Claim::First(first)) => Some(first),
        Ok(Claim::Other) => return Ok(()),
        Err(error) => {
            log::warn!("cannot check for another GameFocus: {error}");
            None
        }
    };
    // 2. Settings and lists.
    let store: Store = Store::open(&store_path)?;
    let settings: Settings = store.settings()?;
    let apps: Vec<apps::App> = store.apps()?;
    // 3. The window.
    let icon: egui::IconData = egui::IconData {
        rgba: art::emblem(WINDOW_ICON_SIZE, art::BRAND),
        width: WINDOW_ICON_SIZE,
        height: WINDOW_ICON_SIZE,
    };
    let options: eframe::NativeOptions = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_NAME)
            .with_inner_size(WINDOW_SIZE)
            .with_min_inner_size(MIN_WINDOW_SIZE)
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |creation: &eframe::CreationContext<'_>| {
            let ctx: egui::Context = creation.egui_ctx.clone();
            // 4. The worker, waking the window with each status.
            let wake_ctx: egui::Context = ctx.clone();
            let setup: EngineSetup = EngineSetup {
                apps: apps.clone(),
                mode: settings.mode,
                restore_delay: settings.restore_delay,
                language: settings.language,
            };
            let engine: Engine = Engine::start(&store_path, setup, move || wake_ctx.request_repaint())?;
            // 5. The tray icon, made here on the event loop's thread as it needs. Without it the app still works.
            let tray: Option<tray::Tray> = tray::Tray::new(&ctx, settings.language, settings.mode)
                .inspect_err(|error: &tray::TrayError| log::warn!("{error}"))
                .ok();
            if let Some(tray) = &tray {
                tray.set_mode(settings.mode);
            }
            // 6. Another start shows this window.
            let visibility: Visibility = Visibility::new(!in_tray);
            if let Some(first) = first {
                let show_ctx: egui::Context = ctx.clone();
                let shown: Visibility = visibility.clone();
                first.watch(move || {
                    shown.show();
                    show_ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    show_ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    show_ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    show_ctx.request_repaint();
                });
            }
            // 7. Ctrl+C, Ctrl+Break, a closed console, logoff and shutdown (an IDE's Stop button sends Ctrl+C) quit as
            // the tray's Exit does: the worker stops and the process exits normally.
            let quit: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));
            let quit_on_signal: Arc<AtomicBool> = Arc::clone(&quit);
            let quit_ctx: egui::Context = ctx.clone();
            if let Err(error) = ctrlc::set_handler(move || {
                quit_on_signal.store(true, Ordering::Release);
                quit_ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                quit_ctx.request_repaint();
            }) {
                log::warn!("cannot handle Ctrl+C: {error}");
            }
            let parts: AppParts = AppParts { store, engine, tray, settings, apps, in_tray, visibility, quit, log_path };
            Ok(Box::new(GameFocusApp::new(&ctx, parts)))
        }),
    )
    // `eframe::Error` isn't `Send + Sync`, so it can't go into `anyhow` directly.
    .map_err(|error: eframe::Error| anyhow!("{error}"))
}
