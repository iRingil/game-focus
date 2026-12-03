//! Update check: asks GitHub for the latest release of GameFocus and compares its version with this one. Runs on a
//! thread of its own: once a day if the user keeps it on (Settings), and when asked in About.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::Duration;

use crate::APP_NAME;

/// The app's repository on GitHub.
pub(crate) const REPOSITORY: &str = "iRingil/game-focus";

/// This version of GameFocus.
pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Longest wait for GitHub's answer.
const TIMEOUT: Duration = Duration::from_secs(15);

/// What the check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// This version is the latest (or newer).
    UpToDate,
    /// A newer version is published.
    Newer {
        /// Its version, "1.3.0".
        version: String,
        /// The release page to download it from.
        url: String,
    },
    /// The repository has no releases yet.
    NoReleases,
}

/// Why the check failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum UpdateError {
    /// GitHub couldn't be reached or answered with an error; the error's own text.
    #[error("{0}")]
    Network(String),
    /// GitHub's answer wasn't what a release looks like; what was wrong.
    #[error("{0}")]
    Answer(String),
}

/// What a check gives: what it found, or why it failed.
pub(crate) type CheckResult = Result<Outcome, UpdateError>;

/// A check running in the background.
#[derive(Debug)]
pub(crate) struct Check {
    /// Where the thread sends its result.
    receiver: Receiver<CheckResult>,
}

impl Check {
    /// Starts checking the latest release of GameFocus against this version.
    pub(crate) fn start() -> Self {
        let (sender, receiver): (Sender<CheckResult>, Receiver<CheckResult>) = mpsc::channel();
        let thread_sender: Sender<CheckResult> = sender.clone();
        let spawned: std::io::Result<thread::JoinHandle<()>> =
            thread::Builder::new().name(String::from("update-check")).spawn(move || {
                // Nobody may be waiting anymore (the window was closed); then the answer is dropped.
                let _ = thread_sender.send(check(REPOSITORY, VERSION));
            });
        if let Err(error) = spawned {
            let _ = sender.send(Err(UpdateError::Network(error.to_string())));
        }
        Self { receiver }
    }

    /// The result once it arrived, `None` while the check runs.
    pub(crate) fn result(&self) -> Option<CheckResult> {
        match self.receiver.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(UpdateError::Network(String::from("the check stopped")))),
        }
    }
}

/// Asks GitHub for the latest release of `repository` and compares it with `current`. Blocks.
///
/// # Errors
///
/// Fails when GitHub can't be reached or its answer can't be read.
fn check(repository: &str, current: &str) -> Result<Outcome, UpdateError> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(TIMEOUT)).build().into();
    let url: String = format!("https://api.github.com/repos/{repository}/releases/latest");
    let answer: Result<ureq::http::Response<ureq::Body>, ureq::Error> = agent
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", &format!("{APP_NAME}/{current}"))
        .call();
    let mut response: ureq::http::Response<ureq::Body> = match answer {
        Ok(response) => response,
        // GitHub answers "not found" for a repository without releases.
        Err(ureq::Error::StatusCode(404)) => return Ok(Outcome::NoReleases),
        Err(error) => return Err(UpdateError::Network(error.to_string())),
    };
    let body: String = response
        .body_mut()
        .read_to_string()
        .map_err(|error: ureq::Error| UpdateError::Network(error.to_string()))?;
    outcome(&body, repository, current)
}

/// The outcome of GitHub's answer `body` (the latest release of `repository` as JSON) for this version `current`.
/// Only a release page of `repository` is taken from the answer; anything else gives way to the repository's own
/// releases page.
///
/// # Errors
///
/// Fails when the answer is not a release with a version.
fn outcome(body: &str, repository: &str, current: &str) -> Result<Outcome, UpdateError> {
    let release: serde_json::Value =
        serde_json::from_str(body).map_err(|error: serde_json::Error| UpdateError::Answer(error.to_string()))?;
    let tag: &str = release.get("tag_name").and_then(serde_json::Value::as_str).unwrap_or_default();
    let url: &str = release.get("html_url").and_then(serde_json::Value::as_str).unwrap_or_default();
    let (Some(latest), Some(this)) = (version_of(tag), version_of(current)) else {
        return Err(UpdateError::Answer(format!("unknown version \"{tag}\"")));
    };
    if latest <= this {
        return Ok(Outcome::UpToDate);
    }
    let version: String = tag.trim_start_matches(['v', 'V']).to_owned();
    let releases: String = format!("https://github.com/{repository}/releases/");
    let url: String = if url.starts_with(&releases) && !url.chars().any(char::is_whitespace) {
        url.to_owned()
    } else {
        log::warn!("unexpected release link {url:?}, using the releases page");
        format!("{releases}latest")
    };
    Ok(Outcome::Newer { version, url })
}

/// Major, minor and patch of "1.3.0" or "v1.3.0"; `None` if it isn't such a version.
fn version_of(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.trim().trim_start_matches(['v', 'V']).split('.').map(|part: &str| part.parse::<u64>().ok());
    let version: (u64, u64, u64) = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Versions are read with or without a "v" and compared as numbers.
    #[test]
    fn versions_are_read_and_compared() {
        assert_eq!(version_of("v1.3.0"), Some((1, 3, 0)));
        assert_eq!(version_of("1.10.2"), Some((1, 10, 2)));
        assert_eq!(version_of("1.2"), None);
        assert_eq!(version_of("1.2.3.4"), None);
        assert_eq!(version_of("latest"), None);
        assert!(version_of("1.10.0") > version_of("1.9.9"), "numbers, not text");
    }

    /// A newer release is reported with its page; the same or an older one is up to date; junk is an error.
    #[test]
    fn the_answer_decides() {
        let release: &str = r#"{"tag_name": "v1.3.0", "html_url": "https://github.com/o/r/releases/tag/v1.3.0"}"#;
        assert_eq!(
            outcome(release, "o/r", "1.0.0"),
            Ok(Outcome::Newer {
                version: String::from("1.3.0"),
                url: String::from("https://github.com/o/r/releases/tag/v1.3.0")
            })
        );
        assert_eq!(outcome(release, "o/r", "1.3.0"), Ok(Outcome::UpToDate));
        assert_eq!(outcome(release, "o/r", "2.0.0"), Ok(Outcome::UpToDate), "a newer build than the release");
        assert!(outcome("{}", "o/r", "1.0.0").is_err());
        assert!(outcome("not json", "o/r", "1.0.0").is_err());
    }

    /// Only a release page of the repository is linked; anything else becomes the releases page.
    #[test]
    fn only_a_release_page_of_the_repository_is_linked() {
        let newer_url = |link: &str| -> String {
            let body: String = format!(r#"{{"tag_name": "v9.0.0", "html_url": "{link}"}}"#);
            match outcome(&body, "o/r", "1.0.0") {
                Ok(Outcome::Newer { url, .. }) => url,
                other => panic!("{other:?}"),
            }
        };
        let fallback: &str = "https://github.com/o/r/releases/latest";
        assert_eq!(
            newer_url("https://github.com/o/r/releases/tag/v9.0.0"),
            "https://github.com/o/r/releases/tag/v9.0.0"
        );
        assert_eq!(newer_url("file:///C:/Windows/System32/calc.exe"), fallback);
        assert_eq!(newer_url("https://evil.example/o/r/releases/"), fallback);
        assert_eq!(newer_url("https://github.com/other/r/releases/tag/v9.0.0"), fallback);
    }

    /// Asks the real GitHub; run by hand: `cargo test real_github -- --ignored`. A repository with releases, and this
    /// one, whose latest release is never newer than the version being built.
    #[test]
    #[ignore = "needs the internet"]
    fn real_github() {
        let found: Result<Outcome, UpdateError> = check("BurntSushi/ripgrep", "1.0.0");
        assert!(matches!(found, Ok(Outcome::Newer { .. })), "{found:?}");
        let found: Result<Outcome, UpdateError> = check(REPOSITORY, VERSION);
        assert!(matches!(found, Ok(Outcome::NoReleases | Outcome::UpToDate)), "{found:?}");
    }
}
