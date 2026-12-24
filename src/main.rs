//! GameFocus: while a game runs, closes chosen background apps to free memory, and starts them again after it.
//!
//! Usage: `GameFocus [--tray]`; with `--tray` (as the sign-in task starts it) the window starts hidden to the tray.

// No console window in release builds; debug builds keep it for log output.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod i18n;
mod system;
mod ui;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::anyhow;
use eframe::egui;

use crate::engine::store::{Settings, Store, WindowPlace};
use crate::engine::{Engine, EngineSetup, apps};
use crate::i18n::{Language, Text, fill};
use crate::system::account::{self, Account};
use crate::system::single_instance::{Claim, FirstInstance};
use crate::system::{log_file, notify, screen, sign_in};
use crate::ui::{AppParts, GameFocusApp, Visibility};
use crate::ui::{art, tray};

/// The product name: what users and Windows see (window, tray, notifications, data folder, autostart task).
pub(crate) const APP_NAME: &str = "GameFocus";

/// Inner size of the window, logical points, when the screen has room for it.
const WINDOW_SIZE: [f32; 2] = [960.0, 720.0];

/// Smallest inner size of the window, logical points.
const MIN_WINDOW_SIZE: [f32; 2] = [960.0, 520.0];

/// What the window's frame and title bar add to its inner size, logical points (Windows 11, with its invisible
/// resize borders).
const WINDOW_FRAME: [f32; 2] = [16.0, 40.0];

/// Size of the window icon, in pixels.
const WINDOW_ICON_SIZE: u32 = 64;

/// Has the DLLs loaded later come from System32 only, not from the exe's folder.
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

/// Where the window opens on the work area `work` (outer position) and its inner size: centered, at most
/// [`WINDOW_SIZE`] and as much as fits, at least [`MIN_WINDOW_SIZE`].
fn placement(work: screen::Area) -> ([f32; 2], [f32; 2]) {
    let [frame_width, frame_height] = WINDOW_FRAME;
    let width: f32 = WINDOW_SIZE[0].min(work.width - frame_width).max(MIN_WINDOW_SIZE[0]);
    let height: f32 = WINDOW_SIZE[1].min(work.height - frame_height).max(MIN_WINDOW_SIZE[1]);
    let left: f32 = work.left + ((work.width - width - frame_width) / 2.0).max(0.0);
    let top: f32 = work.top + ((work.height - height - frame_height) / 2.0).max(0.0);
    ([left, top], [width, height])
}

/// Renderer setup: Direct3D 12 only, unless `WGPU_BACKEND` names others; no power preference (the GPU Windows gives
/// first), unless `WGPU_POWER_PREF` sets one.
fn renderer_options() -> eframe::egui_wgpu::WgpuConfiguration {
    let mut setup: eframe::egui_wgpu::WgpuSetupCreateNew =
        eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = eframe::wgpu::Backends::from_env().unwrap_or(eframe::wgpu::Backends::DX12);
    setup.power_preference = eframe::wgpu::PowerPreference::from_env().unwrap_or(eframe::wgpu::PowerPreference::None);
    eframe::egui_wgpu::WgpuConfiguration {
        wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(setup),
        ..Default::default()
    }
}

/// Program entry point: runs GameFocus; a failure that stops it is logged and shown in a message box, as a program
/// without a console has nowhere else to tell it.
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log::error!("GameFocus could not start: {error:#}");
            let folder: String = Store::default_path()
                .ok()
                .and_then(|path: PathBuf| path.parent().map(Path::to_path_buf))
                .map_or_else(String::new, |folder: PathBuf| folder.display().to_string());
            let text: &str = Language::of_system().text(Text::StartFailed);
            notify::error_box(&fill(text, &[&format!("{error:#}"), &folder]));
            ExitCode::FAILURE
        }
    }
}

/// The account GameFocus runs as, and the one signed in to Windows, when they differ (the UAC prompt was answered
/// with another administrator's password); `None` when they match or can't be told.
fn other_account() -> Option<(Account, Account)> {
    let own: Account = account::own()
        .inspect_err(|error: &windows::core::Error| log::warn!("cannot read the own account: {error}"))
        .ok()?;
    let signed_in: Account = account::signed_in()
        .inspect_err(|error: &windows::core::Error| log::warn!("cannot read the signed-in account: {error}"))
        .ok()
        .flatten()?;
    (!own.same(&signed_in)).then_some((own, signed_in))
}

/// Runs GameFocus until it quits.
///
/// # Errors
///
/// Fails when the data folder, the database or the window can't be set up, or the worker can't start.
fn run() -> anyhow::Result<()> {
    // 0. One GameFocus per session: a second start shows the running window instead, and leaves its log alone.
    let claim: windows::core::Result<Claim> = Claim::take();
    if matches!(claim, Ok(Claim::Other)) {
        return Ok(());
    }
    // 1. The data folder (settings, log) and the log, before anything that may go wrong.
    let store_path: PathBuf = Store::default_path()?;
    let log_path: Option<PathBuf> = store_path.parent().and_then(log_file::start);
    // GameFocus serves the account signed in: with another one's rights it would keep that one's lists and sign-in
    // task, and start the player's apps as that account.
    if let Some((own, signed_in)) = other_account() {
        log::error!("started as another account than the one signed in: quitting");
        let text: &str = Language::of_system().text(Text::OtherAccount);
        notify::error_box(&fill(text, &[&own.to_string(), &signed_in.to_string()]));
        return Ok(());
    }
    load_dlls_from_system32();
    let in_tray: bool = std::env::args().skip(1).any(|arg: String| arg == sign_in::TRAY_OPTION);
    let first: Option<FirstInstance> = match claim {
        Ok(Claim::First(first)) => Some(first),
        Ok(Claim::Other) => None,
        Err(error) => {
            log::warn!("cannot check for another GameFocus: {error}");
            None
        }
    };
    // 2. Settings and lists.
    let store: Store = Store::open(&store_path)?;
    let settings: Settings = store.settings()?;
    let apps: Vec<apps::App> = store.apps()?;
    // Hidden to the tray when GameFocus quit from there.
    let in_tray: bool = in_tray
        || store
            .window_hidden()
            .inspect_err(|error: &engine::store::StoreError| log::warn!("cannot read the window's state: {error}"))
            .unwrap_or(false);
    // Where the window was, if that place is still on a monitor.
    let saved_place: Option<WindowPlace> = store
        .window_place()
        .inspect_err(|error: &engine::store::StoreError| log::warn!("cannot read the window's place: {error}"))
        .ok()
        .flatten()
        .filter(|place: &WindowPlace| screen::title_bar_visible(place.left, place.top, place.width));
    // 3. The window.
    let icon: egui::IconData = egui::IconData {
        rgba: art::emblem(WINDOW_ICON_SIZE, art::BRAND),
        width: WINDOW_ICON_SIZE,
        height: WINDOW_ICON_SIZE,
    };
    // Where it was, or centered in the work area (the screen without the taskbar), as tall as fits.
    let (position, size): (Option<[f32; 2]>, [f32; 2]) = match saved_place {
        Some(place) => {
            (Some([place.left, place.top]), [place.width.max(MIN_WINDOW_SIZE[0]), place.height.max(MIN_WINDOW_SIZE[1])])
        }
        None => screen::work_area().map_or((None, WINDOW_SIZE), |work: screen::Area| {
            let (position, size): ([f32; 2], [f32; 2]) = placement(work);
            (Some(position), size)
        }),
    };
    let mut viewport: egui::ViewportBuilder =
        egui::ViewportBuilder::default().with_maximized(saved_place.is_some_and(|place: WindowPlace| place.maximized));
    if let Some(position) = position {
        viewport = viewport.with_position(position);
    }
    let options: eframe::NativeOptions = eframe::NativeOptions {
        viewport: viewport
            .with_title(APP_NAME)
            .with_inner_size(size)
            .with_min_inner_size(MIN_WINDOW_SIZE)
            .with_icon(icon),
        wgpu_options: renderer_options(),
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
                check_updates: settings.check_updates,
                free_memory: settings.free_memory,
                pause_updates: settings.pause_updates,
            };
            let engine: Engine = Engine::start(&store_path, setup, move || wake_ctx.request_repaint())?;
            // 5. The tray icon, made here on the event loop's thread as it needs. Without it the app still works.
            let tray: Option<tray::Tray> = tray::Tray::new(&ctx, settings.language, settings.mode)
                .inspect_err(|error: &tray::TrayError| log::warn!("{error}"))
                .ok();
            if let Some(tray) = &tray {
                tray.set_mode(settings.mode);
            }
            // 6. Ctrl+C, Ctrl+Break and a closed console (debug builds) quit as the tray's Exit does: the worker stops
            // and the process exits normally. Signing out and shutting down end the process without that; the window's
            // place is stored as it changes, and apps closed for a game stay remembered and come back at the next
            // start.
            let quit: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));
            let quit_now = |quit: &Arc<AtomicBool>, ctx: &egui::Context| {
                let quit: Arc<AtomicBool> = Arc::clone(quit);
                let ctx: egui::Context = ctx.clone();
                move || {
                    quit.store(true, Ordering::Release);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    ctx.request_repaint();
                }
            };
            if let Err(error) = ctrlc::set_handler(quit_now(&quit, &ctx)) {
                log::warn!("cannot handle Ctrl+C: {error}");
            }
            // 7. Another start shows this window; the installer asks it to quit.
            let visibility: Visibility = Visibility::new(!in_tray);
            if let Some(first) = first {
                let show_ctx: egui::Context = ctx.clone();
                let shown: Visibility = visibility.clone();
                let show = move || {
                    shown.show();
                    show_ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    show_ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    show_ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    show_ctx.request_repaint();
                };
                first.watch(show, quit_now(&quit, &ctx));
            }
            let parts: AppParts = AppParts {
                store,
                engine,
                tray,
                settings,
                apps,
                in_tray,
                visibility,
                quit,
                log_path,
                window_place: saved_place,
            };
            Ok(Box::new(GameFocusApp::new(&ctx, parts)))
        }),
    )
    // `eframe::Error` isn't `Send + Sync`, so it can't go into `anyhow` directly.
    .map_err(|error: eframe::Error| anyhow!("{error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A work area of `width` × `height` points at the screen's corner.
    fn work(width: f32, height: f32) -> screen::Area {
        screen::Area { left: 0.0, top: 0.0, width, height }
    }

    /// On a big screen the window has its full size, centered; on smaller ones it is as tall as fits (title bar
    /// included), never below the minimum.
    #[test]
    fn the_window_fits_the_work_area() {
        assert_eq!(placement(work(2560.0, 1392.0)), ([792.0, 316.0], [960.0, 720.0]));
        // 1440 × 900 at 150 % minus the taskbar: fits whole.
        assert_eq!(placement(work(1440.0, 852.0)), ([232.0, 46.0], [960.0, 720.0]));
        // 1366 × 768 at 100 %: shorter, from the top.
        assert_eq!(placement(work(1366.0, 720.0)), ([195.0, 0.0], [960.0, 680.0]));
        // 1366 × 768 at 125 %: the minimum height.
        assert_eq!(placement(work(1093.0, 576.0)).1, [960.0, 536.0]);
        assert_eq!(placement(work(1000.0, 400.0)).1, [960.0, 520.0]);
    }
}
