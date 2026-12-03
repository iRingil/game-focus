//! The log: `GameFocus.log` in the data folder (release builds have no console), and in debug builds the console
//! too. Panics are logged before the process (or the thread) goes.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::APP_NAME;

/// What is logged unless `RUST_LOG` says otherwise: GameFocus's own messages from `info`, others' warnings.
const DEFAULT_FILTER: &str = "warn,GameFocus=info";

/// Where the log lines go: the file, and the console in debug builds.
struct Writer {
    /// The log file, if it could be opened.
    file: Option<File>,
}

impl Write for Writer {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        if let Some(file) = &mut self.file {
            // A log that cannot be written must not stop GameFocus.
            let _ = file.write_all(buffer);
        }
        if cfg!(debug_assertions) {
            let _ = std::io::stderr().write_all(buffer);
        }
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if let Some(file) = &mut self.file {
            let _ = file.flush();
        }
        Ok(())
    }
}

/// The local date and time now, as `2026-12-03 02:59:07`.
fn local_time() -> String {
    // SAFETY: no preconditions; returns the local time by value.
    let now: SYSTEMTIME = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond)
}

/// Starts logging to `GameFocus.log` in `folder` and logging panics; returns the log's path when the file is open.
///
/// Each start begins a new log: the previous run's is kept as `GameFocus.old.log` (replacing the older one), so the log
/// holds one run and the one before it.
pub(crate) fn start(folder: &Path) -> Option<PathBuf> {
    let path: PathBuf = folder.join(format!("{APP_NAME}.log"));
    // No log yet (the first start) is not a failure.
    let _ = std::fs::rename(&path, folder.join(format!("{APP_NAME}.old.log")));
    let file: Option<File> = OpenOptions::new().create(true).write(true).truncate(true).open(&path).ok();
    let opened: bool = file.is_some();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(DEFAULT_FILTER))
        .target(env_logger::Target::Pipe(Box::new(Writer { file })))
        // Local time, as the status bar shows it (env_logger's own is UTC).
        .format(|buffer: &mut env_logger::fmt::Formatter, record: &log::Record<'_>| {
            writeln!(buffer, "{} {:<5} {}: {}", local_time(), record.level(), record.target(), record.args())
        })
        .init();
    // A panic is a bug: its message and place go to the log, then Rust's own handling goes on.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info: &std::panic::PanicHookInfo<'_>| {
        log::error!("panic: {info}");
        default_hook(info);
    }));
    if !opened {
        log::warn!("cannot open the log file {}", path.display());
    }
    opened.then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A panic in a thread lands in the log file, with its message and place.
    #[test]
    #[ignore = "sets the process's logger and panic hook"]
    fn live_panic_is_logged() {
        let folder: PathBuf = std::env::temp_dir().join("gamefocus-log-test");
        std::fs::create_dir_all(&folder).expect("folder");
        let path: PathBuf = start(&folder).expect("log opened");
        let crashed: std::thread::Result<()> = std::thread::spawn(|| panic!("test panic")).join();
        assert!(crashed.is_err());
        let log: String = std::fs::read_to_string(&path).expect("log read");
        assert!(log.contains("panic: panicked at") && log.contains("test panic"), "{log}");
        std::fs::remove_dir_all(&folder).expect("cleaned up");
    }
}
