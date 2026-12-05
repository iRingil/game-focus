//! Pausing Windows Update for a game, the way Settings → Windows Update pauses it: the pause's start and end times in
//! `UX\Settings`, then the Update Orchestrator service is restarted to take them in. Resuming removes them and the
//! service's own pause state.
//!
//! Updates paused already, or turned off by a service or a policy (as tweakers do), are left alone.

use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::System::Services::{
    ControlService, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_HANDLE, SC_MANAGER_CONNECT,
    SERVICE_CONTROL_STOP, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START, SERVICE_STATUS, SERVICE_STOP,
    SERVICE_STOPPED, StartServiceW,
};
use windows::core::{Owned, w};

use crate::i18n::{Language, Text};

/// Where Settings keeps the pause.
const UX_SETTINGS: &str = r"SOFTWARE\Microsoft\WindowsUpdate\UX\Settings";

/// Where the update service keeps whether it is paused.
const POLICY_SETTINGS: &str = r"SOFTWARE\Microsoft\WindowsUpdate\UpdatePolicy\Settings";

/// The start times of a pause in `UX\Settings`.
const START_VALUES: [&str; 3] =
    ["PauseFeatureUpdatesStartTime", "PauseQualityUpdatesStartTime", "PauseUpdatesStartTime"];

/// The end times of a pause in `UX\Settings`.
const END_VALUES: [&str; 3] = ["PauseFeatureUpdatesEndTime", "PauseQualityUpdatesEndTime", "PauseUpdatesExpiryTime"];

/// The end of the whole pause, the one Settings shows.
const EXPIRY_VALUE: &str = "PauseUpdatesExpiryTime";

/// The service's flags of a pause in force, in `UpdatePolicy\Settings`.
const STATUS_VALUES: [&str; 2] = ["PausedFeatureStatus", "PausedQualityStatus"];

/// The service's dates of a pause, in `UpdatePolicy\Settings`.
const DATE_VALUES: [&str; 2] = ["PausedFeatureDate", "PausedQualityDate"];

/// The services of Windows Update: any of them turned off means updates are turned off.
const SERVICES: [&str; 5] = ["wuauserv", "UsoSvc", "WaaSMedicSvc", "BITS", "DoSvc"];

/// The `Start` value of a service that is turned off.
const SERVICE_DISABLED: u32 = 4;

/// Policies that turn updates (or their pause) off when set to 1: key under `Policies\...\WindowsUpdate`, value.
const POLICIES: [(&str, &str); 4] = [
    (r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate", "DisableWindowsUpdateAccess"),
    (r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate", "SetDisablePauseUXAccess"),
    (r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU", "NoAutoUpdate"),
    (r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU", "UseWUServer"),
];

/// How long a pause lasts: it ends by itself should GameFocus not resume it.
const PAUSE_LENGTH_SECONDS: u64 = 24 * 60 * 60;

/// How long the service may take to stop.
const STOP_TIMEOUT: Duration = Duration::from_secs(30);

/// How often a stopping service is looked at.
const STOP_POLL: Duration = Duration::from_millis(200);

/// Seconds in a day.
const DAY_SECONDS: u64 = 24 * 60 * 60;

/// A failure while pausing or resuming updates.
#[derive(Debug, thiserror::Error)]
pub(crate) enum UpdatesError {
    /// The registry could not be read or written.
    #[error("registry: {0}")]
    Registry(#[from] windows::core::Error),
    /// A Win32 call failed.
    #[error("{call} failed: {source}")]
    Win32 {
        /// The function that failed.
        call: &'static str,
        /// The error Windows returned.
        #[source]
        source: windows::core::Error,
    },
    /// The service did not stop in time.
    #[error("the Update Orchestrator service did not stop")]
    NotStopped,
}

impl UpdatesError {
    /// Why it failed, for the user in `language`: Windows' own text (in the language of Windows), or GameFocus's.
    pub(crate) fn reason(&self, language: Language) -> String {
        match self {
            Self::Registry(source) | Self::Win32 { source, .. } => source.to_string(),
            Self::NotStopped => language.text(Text::ReasonServiceNotStopped).to_owned(),
        }
    }
}

/// Why updates are left alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Blocker {
    /// A pause is in force already.
    Paused,
    /// A service of Windows Update is turned off.
    ServiceDisabled(&'static str),
    /// A policy turns updates or their pause off.
    Policy(&'static str),
}

/// Why updates must be left alone now, if they must.
///
/// # Errors
///
/// Fails when `UX\Settings` cannot be read.
pub(crate) fn blocker() -> Result<Option<Blocker>, UpdatesError> {
    let machine: &windows_registry::Key = windows_registry::LOCAL_MACHINE;
    for service in SERVICES {
        let start: Option<u32> = machine
            .open(format!(r"SYSTEM\CurrentControlSet\Services\{service}"))
            .and_then(|key: windows_registry::Key| key.get_u32("Start"))
            .ok();
        if start == Some(SERVICE_DISABLED) {
            return Ok(Some(Blocker::ServiceDisabled(service)));
        }
    }
    for (path, value) in POLICIES {
        let set: Option<u32> = machine.open(path).and_then(|key: windows_registry::Key| key.get_u32(value)).ok();
        if set == Some(1) {
            return Ok(Some(Blocker::Policy(value)));
        }
    }
    let expiry: Option<String> = machine.open(UX_SETTINGS)?.get_string(EXPIRY_VALUE).ok();
    let in_force: bool = machine.open(POLICY_SETTINGS).ok().is_some_and(|key: windows_registry::Key| {
        STATUS_VALUES.iter().any(|value: &&str| key.get_u32(value).ok() == Some(1))
    });
    if in_force || expiry.is_some_and(|expiry: String| pause_in_force(&expiry, unix_seconds())) {
        return Ok(Some(Blocker::Paused));
    }
    Ok(None)
}

/// Whether a pause ending at `expiry` (as Settings writes it) is in force at `now` (Unix seconds); an end in another
/// form counts as in force.
fn pause_in_force(expiry: &str, now: u64) -> bool {
    !is_iso_utc(expiry) || expiry > iso_utc(now).as_str()
}

/// Pauses updates for a day from now, as Settings does; returns the end written, which [`resume`] takes.
///
/// # Errors
///
/// Fails when the registry cannot be written or the service cannot be restarted.
pub(crate) fn pause() -> Result<String, UpdatesError> {
    let now: u64 = unix_seconds();
    let (start, end): (String, String) = (iso_utc(now), iso_utc(now.saturating_add(PAUSE_LENGTH_SECONDS)));
    let settings: windows_registry::Key = windows_registry::LOCAL_MACHINE.create(UX_SETTINGS)?;
    for value in START_VALUES {
        settings.set_string(value, &start)?;
    }
    for value in END_VALUES {
        settings.set_string(value, &end)?;
    }
    restart_orchestrator()?;
    Ok(end)
}

/// Resumes updates paused by [`pause`] with the end `expiry`; a pause changed since (by the user, or another program)
/// is left alone. Returns whether it was resumed.
///
/// # Errors
///
/// Fails when the registry cannot be written or the service cannot be restarted.
pub(crate) fn resume(expiry: &str) -> Result<bool, UpdatesError> {
    let settings: windows_registry::Key = windows_registry::LOCAL_MACHINE.create(UX_SETTINGS)?;
    if settings.get_string(EXPIRY_VALUE).ok().as_deref() != Some(expiry) {
        return Ok(false);
    }
    // A value already gone is no failure.
    for value in START_VALUES.iter().chain(END_VALUES.iter()) {
        let _ = settings.remove_value(value);
    }
    // The service keeps its pause otherwise (checked: Settings still showed it paused).
    let policy: windows_registry::Key = windows_registry::LOCAL_MACHINE.create(POLICY_SETTINGS)?;
    for value in STATUS_VALUES {
        policy.set_u32(value, 0)?;
    }
    for value in DATE_VALUES {
        let _ = policy.remove_value(value);
    }
    restart_orchestrator()?;
    Ok(true)
}

/// Restarts the Update Orchestrator service (`UsoSvc`), which reads the pause when it starts.
///
/// # Errors
///
/// Fails when the service cannot be opened, stopped or started.
fn restart_orchestrator() -> Result<(), UpdatesError> {
    let win32 = |call: &'static str| move |source: windows::core::Error| UpdatesError::Win32 { call, source };
    // SAFETY: plain call; the returned handle is owned by `Owned` and closed on drop.
    let manager: Owned<SC_HANDLE> =
        unsafe { Owned::new(OpenSCManagerW(None, None, SC_MANAGER_CONNECT).map_err(win32("OpenSCManagerW"))?) };
    // SAFETY: `manager` is open; the name is a static wide string; the handle is owned by `Owned`.
    let service: Owned<SC_HANDLE> = unsafe {
        Owned::new(
            OpenServiceW(*manager, w!("UsoSvc"), SERVICE_STOP | SERVICE_START | SERVICE_QUERY_STATUS)
                .map_err(win32("OpenServiceW"))?,
        )
    };
    let mut status: SERVICE_STATUS = SERVICE_STATUS::default();
    let started: Instant = Instant::now();
    loop {
        // SAFETY: `service` is open with SERVICE_QUERY_STATUS; `status` is a valid out pointer.
        unsafe { QueryServiceStatus(*service, &raw mut status) }.map_err(win32("QueryServiceStatus"))?;
        if status.dwCurrentState == SERVICE_STOPPED {
            break;
        }
        if started.elapsed() > STOP_TIMEOUT {
            return Err(UpdatesError::NotStopped);
        }
        // A service just started refuses the stop for a while (checked: right after a restart): ask until it stops.
        if status.dwCurrentState == SERVICE_RUNNING {
            // SAFETY: `service` is open with SERVICE_STOP; `status` is a valid out pointer.
            let _ = unsafe { ControlService(*service, SERVICE_CONTROL_STOP, &raw mut status) };
        }
        thread::sleep(STOP_POLL);
    }
    // SAFETY: `service` is open with SERVICE_START; no arguments.
    unsafe { StartServiceW(*service, None) }.map_err(win32("StartServiceW"))
}

/// Seconds since 1970 now (0 if the clock is before it).
fn unix_seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since: Duration| since.as_secs())
}

/// `seconds` since 1970 as Settings writes times: `2026-12-05T06:10:13Z` (UTC).
fn iso_utc(seconds: u64) -> String {
    let days: u64 = seconds / DAY_SECONDS;
    let rest: u64 = seconds % DAY_SECONDS;
    let (year, month, day): (u64, u64, u64) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// Whether `text` has the form [`iso_utc`] writes (so that two such texts compare as their times).
fn is_iso_utc(text: &str) -> bool {
    let bytes: &[u8] = text.as_bytes();
    bytes.len() == 20
        && bytes.iter().enumerate().all(|(index, byte): (usize, &u8)| match index {
            4 | 7 => *byte == b'-',
            10 => *byte == b'T',
            13 | 16 => *byte == b':',
            19 => *byte == b'Z',
            _ => byte.is_ascii_digit(),
        })
}

/// The date (year, month, day) `days` after 1970-01-01, in the Gregorian calendar (Howard Hinnant's algorithm).
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let shifted: u64 = days.saturating_add(719_468);
    let era: u64 = shifted / 146_097;
    let day_of_era: u64 = shifted % 146_097;
    let year_of_era: u64 = day_of_era
        .saturating_sub(day_of_era / 1460)
        .saturating_add(day_of_era / 36_524)
        .saturating_sub(day_of_era / 146_096)
        / 365;
    let year_start: u64 =
        year_of_era.saturating_mul(365).saturating_add(year_of_era / 4).saturating_sub(year_of_era / 100);
    let day_of_year: u64 = day_of_era.saturating_sub(year_start);
    let month_index: u64 = day_of_year.saturating_mul(5).saturating_add(2) / 153;
    let day: u64 = day_of_year.saturating_sub(month_index.saturating_mul(153).saturating_add(2) / 5).saturating_add(1);
    let month: u64 = if month_index < 10 { month_index.saturating_add(3) } else { month_index.saturating_sub(9) };
    let year: u64 = year_of_era.saturating_add(era.saturating_mul(400)).saturating_add(u64::from(month <= 2));
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Times come out as Settings writes them.
    #[test]
    fn writes_times_as_settings_does() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(iso_utc(1_796_451_013), "2026-12-05T06:10:13Z");
        assert!(is_iso_utc(&iso_utc(1_796_451_013)));
        assert!(!is_iso_utc("2026-12-05 06:10:13"));
    }

    /// A pause is in force until its end; an end in another form counts as in force.
    #[test]
    fn tells_a_pause_in_force() {
        let now: u64 = 1_796_451_013;
        assert!(pause_in_force("2026-12-06T06:10:13Z", now));
        assert!(!pause_in_force("2026-11-10T19:08:07Z", now));
        assert!(!pause_in_force("2026-12-05T06:10:13Z", now));
        assert!(pause_in_force("06.12.2026", now));
    }

    /// Live check: tells why updates would be left alone, if they would.
    #[test]
    #[ignore = "reads the Windows Update state of this computer"]
    fn live_blocker() {
        println!("blocker: {:?}", blocker());
    }

    /// Live check: pauses updates, then resumes them (only where nothing blocks it).
    #[test]
    #[ignore = "pauses and resumes Windows Update on this computer"]
    fn live_pause_and_resume() {
        let blocked: Option<Blocker> = blocker().expect("state read");
        println!("blocker before: {blocked:?}");
        if blocked.is_some() {
            return;
        }
        let expiry: String = pause().expect("paused");
        println!("paused until {expiry}; blocker now: {:?}", blocker());
        println!("resumed: {:?}; blocker after: {:?}", resume(&expiry), blocker());
    }
}
