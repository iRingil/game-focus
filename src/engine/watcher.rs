//! Auto mode's decisions: when a game starts, close the background apps (and free memory for it); when no game has
//! run for the restore delay, start them again. Pure logic: the caller says which game runs and what time it is.

use std::time::{Duration, Instant};

use crate::engine::apps::AppId;
use crate::engine::store::StoredName;

/// How GameFocus works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Mode {
    /// It watches for games and closes and restores the background apps by itself.
    #[default]
    Auto,
    /// It does nothing by itself; the user closes and starts the apps with two buttons.
    Manual,
}

impl StoredName for Mode {
    const ALL: &'static [Self] = &[Self::Auto, Self::Manual];

    fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Manual => "manual",
        }
    }
}

/// Where Auto mode is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    /// No game runs and the background apps are as the user left them.
    Idle,
    /// A game runs; the background apps were closed.
    Playing {
        /// The game seen running.
        game: AppId,
    },
    /// No game runs anymore; the apps are started again once the restore delay has passed since `since`.
    Restoring {
        /// When the last game was last seen gone.
        since: Instant,
    },
}

/// What the caller has to do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// A game started: close the running background apps and remember them.
    CloseApps,
    /// A game started again before the apps came back: they stay closed.
    GameAgain,
    /// Start again the apps that were closed.
    RestoreApps,
}

/// Auto mode's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Watcher {
    /// Where it is.
    phase: Phase,
    /// How long no game must run before the apps are started again.
    restore_delay: Duration,
}

impl Watcher {
    /// A watcher starting at `now`; `apps_closed` tells that apps closed earlier (before a restart of GameFocus, or in
    /// Manual mode) are still to be brought back.
    pub(crate) fn new(restore_delay: Duration, apps_closed: bool, now: Instant) -> Self {
        let phase: Phase = if apps_closed { Phase::Restoring { since: now } } else { Phase::Idle };
        Self { phase, restore_delay }
    }

    /// Where it is now.
    pub(crate) fn phase(&self) -> Phase {
        self.phase
    }

    /// Changes the restore delay (a setting).
    pub(crate) fn set_restore_delay(&mut self, restore_delay: Duration) {
        self.restore_delay = restore_delay;
    }

    /// When the apps are started again, while restoring.
    pub(crate) fn restore_at(&self) -> Option<Instant> {
        match self.phase {
            Phase::Restoring { since } => since.checked_add(self.restore_delay),
            Phase::Idle | Phase::Playing { .. } => None,
        }
    }

    /// Time left until the apps are started again, while restoring.
    pub(crate) fn restore_in(&self, now: Instant) -> Option<Duration> {
        match self.phase {
            Phase::Restoring { since } => Some(self.restore_delay.saturating_sub(now.saturating_duration_since(since))),
            Phase::Idle | Phase::Playing { .. } => None,
        }
    }

    /// Takes in which game runs now (`None`: none of the list) and says what to do.
    pub(crate) fn update(&mut self, game: Option<AppId>, now: Instant) -> Option<Step> {
        match (self.phase, game) {
            // A game started: close the apps.
            (Phase::Idle, Some(game)) => {
                self.phase = Phase::Playing { game };
                Some(Step::CloseApps)
            }
            // A game starts again before the apps came back (another one, or the same restarted): they stay closed.
            (Phase::Restoring { .. }, Some(game)) => {
                self.phase = Phase::Playing { game };
                Some(Step::GameAgain)
            }
            // Still playing (or another game of the list took over).
            (Phase::Playing { .. }, Some(game)) => {
                self.phase = Phase::Playing { game };
                None
            }
            // The game is gone: start counting the delay, and restore at once if it is zero.
            (Phase::Playing { .. }, None) => {
                self.phase = Phase::Restoring { since: now };
                self.restore_if_due(now)
            }
            (Phase::Restoring { .. }, None) => self.restore_if_due(now),
            (Phase::Idle, None) => None,
        }
    }

    /// Restores when the delay has passed.
    fn restore_if_due(&mut self, now: Instant) -> Option<Step> {
        let due: bool = self.restore_in(now).is_some_and(|left: Duration| left.is_zero());
        if due {
            self.phase = Phase::Idle;
            Some(Step::RestoreApps)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The game of the tests.
    const GAME: AppId = AppId(7);
    /// The restore delay of the tests.
    const DELAY: Duration = Duration::from_secs(15);

    /// `seconds` after `start`.
    fn at(start: Instant, seconds: u64) -> Instant {
        start.checked_add(Duration::from_secs(seconds)).expect("a time within range")
    }

    /// A game closes the apps once; they come back only after the delay without a game.
    #[test]
    fn closes_once_and_restores_after_the_delay() {
        let start: Instant = Instant::now();
        let mut watcher: Watcher = Watcher::new(DELAY, false, start);
        assert_eq!(watcher.update(None, start), None);
        assert_eq!(watcher.update(Some(GAME), at(start, 5)), Some(Step::CloseApps));
        assert_eq!(watcher.update(Some(GAME), at(start, 10)), None);
        assert_eq!(watcher.update(None, at(start, 20)), None);
        assert_eq!(watcher.restore_in(at(start, 25)), Some(Duration::from_secs(10)));
        assert_eq!(watcher.update(None, at(start, 30)), None);
        assert_eq!(watcher.update(None, at(start, 35)), Some(Step::RestoreApps));
        assert_eq!(watcher.phase(), Phase::Idle);
    }

    /// A game back within the delay keeps the apps closed and restarts the count when it is gone again.
    #[test]
    fn a_game_back_within_the_delay_keeps_the_apps_closed() {
        let start: Instant = Instant::now();
        let mut watcher: Watcher = Watcher::new(DELAY, false, start);
        assert_eq!(watcher.update(Some(GAME), start), Some(Step::CloseApps));
        assert_eq!(watcher.update(None, at(start, 5)), None);
        assert_eq!(watcher.update(Some(AppId(8)), at(start, 10)), Some(Step::GameAgain));
        assert_eq!(watcher.update(None, at(start, 15)), None);
        assert_eq!(watcher.update(None, at(start, 25)), None);
        assert_eq!(watcher.update(None, at(start, 30)), Some(Step::RestoreApps));
    }

    /// Apps left closed by an earlier run come back after the delay, or stay closed if a game runs.
    #[test]
    fn apps_left_closed_are_restored_unless_a_game_runs() {
        let start: Instant = Instant::now();
        let mut watcher: Watcher = Watcher::new(DELAY, true, start);
        assert_eq!(watcher.update(None, at(start, 15)), Some(Step::RestoreApps));
        let mut playing: Watcher = Watcher::new(DELAY, true, start);
        assert_eq!(playing.update(Some(GAME), at(start, 1)), Some(Step::GameAgain));
        assert_eq!(playing.phase(), Phase::Playing { game: GAME });
    }

    /// A zero delay restores as soon as the game is gone.
    #[test]
    fn zero_delay_restores_at_once() {
        let start: Instant = Instant::now();
        let mut watcher: Watcher = Watcher::new(Duration::ZERO, false, start);
        assert_eq!(watcher.update(Some(GAME), start), Some(Step::CloseApps));
        assert_eq!(watcher.update(None, at(start, 1)), Some(Step::RestoreApps));
    }

    /// Modes read back as stored.
    #[test]
    fn modes_round_trip() {
        for mode in [Mode::Auto, Mode::Manual] {
            assert_eq!(Mode::from_key(mode.key()), Some(mode));
        }
    }
}
