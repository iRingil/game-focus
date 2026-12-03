//! What happened, for the window's status bar: a game came or went, apps were closed or started, something failed.
//! Every event is logged as well.

use std::path::PathBuf;

use windows::Win32::System::SystemInformation::GetLocalTime;

/// The local time of day an event happened at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Clock {
    /// Hour, 0–23.
    hour: u16,
    /// Minute, 0–59.
    minute: u16,
}

impl Clock {
    /// The local time now.
    pub(crate) fn now() -> Self {
        // SAFETY: no preconditions; returns the local time by value.
        let time: windows::Win32::Foundation::SYSTEMTIME = unsafe { GetLocalTime() };
        Self { hour: time.wHour, minute: time.wMinute }
    }
}

impl std::fmt::Display for Clock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:02}:{:02}", self.hour, self.minute)
    }
}

/// Why an app or game did not start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StartFailure {
    /// Its exe (or launcher) is not there: removed, renamed, its drive gone.
    Missing(PathBuf),
    /// Windows refused, with its message.
    Refused(String),
}

/// Something that happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EventKind {
    /// GameFocus started.
    Started,
    /// A game from the list runs now; its name.
    GameRunning(String),
    /// The game no longer runs; its name.
    GameEnded(String),
    /// Play started a game (or its launcher); its name.
    Launched(String),
    /// Background apps were closed: how many, and the memory they held, in bytes.
    AppsClosed {
        /// How many were closed.
        count: usize,
        /// The memory they held.
        freed: u64,
    },
    /// Background apps were started: how many.
    AppsStarted(usize),
    /// These apps could not be closed; their names.
    NotClosed(Vec<String>),
    /// An app or game did not start: its name and why.
    NotStarted(String, StartFailure),
    /// The worker ended by an internal error: nothing is watched any more.
    WatchingStopped,
    /// Another problem, as its message (the database, the sign-in task, reading an app).
    Problem(String),
}

impl EventKind {
    /// Whether it is a failure (shown in red).
    pub(crate) fn is_failure(&self) -> bool {
        matches!(self, Self::NotClosed(_) | Self::NotStarted(..) | Self::WatchingStopped | Self::Problem(_))
    }
}

/// An event with its time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Event {
    /// When it happened.
    pub(crate) at: Clock,
    /// What happened.
    pub(crate) kind: EventKind,
}

impl Event {
    /// `kind`, happening now; logged (failures as warnings).
    pub(crate) fn now(kind: EventKind) -> Self {
        if kind.is_failure() {
            log::warn!("event: {kind:?}");
        } else {
            log::info!("event: {kind:?}");
        }
        Self { at: Clock::now(), kind }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The time shows as hours and minutes with two digits each.
    #[test]
    fn clock_shows_two_digits() {
        assert_eq!(Clock { hour: 7, minute: 5 }.to_string(), "07:05");
    }
}
