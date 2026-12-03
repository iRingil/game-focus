//! Opening a file, a folder or a web link through Windows Explorer, with the user's ordinary rights.

use std::path::{Path, PathBuf};

use crate::system::control::Launch;

/// Full path of Windows Explorer.
fn explorer() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
        .join("explorer.exe")
}

/// Opens `path` (a file with its program, a folder in Explorer) with the user's ordinary rights; a failure is logged.
pub(crate) fn open(path: &Path) {
    let quoted: String = format!("\"{}\"", path.display());
    if let Err(error) = Launch::given(&explorer(), &quoted, false).start() {
        log::warn!("cannot open {}: {error}", path.display());
    }
}

/// Opens the web link `url` in the default browser with the user's ordinary rights; anything but an `https` link
/// without spaces or quotes is refused.
pub(crate) fn open_link(url: &str) {
    if !is_web_link(url) {
        log::warn!("not opening {url:?}: not a web link");
        return;
    }
    if let Err(error) = Launch::given(&explorer(), url, false).start() {
        log::warn!("cannot open {url}: {error}");
    }
}

/// Whether `url` is an `https` link with nothing Explorer could read as more arguments.
fn is_web_link(url: &str) -> bool {
    url.starts_with("https://") && !url.chars().any(|c: char| c.is_whitespace() || c == '"')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only plain https links pass.
    #[test]
    fn only_web_links_are_opened() {
        assert!(is_web_link("https://github.com/iRingil/game-focus"));
        assert!(!is_web_link("http://example.com"));
        assert!(!is_web_link(r"C:\Windows\System32\calc.exe"));
        assert!(!is_web_link("https://example.com\" C:\\evil.exe"));
        assert!(!is_web_link("https://example.com /x"));
    }
}
