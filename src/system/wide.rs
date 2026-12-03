//! UTF-16 text as Windows hands it over: buffers that end at a NUL, and bytes read from files and other processes.

/// The UTF-16 units of little-endian `bytes` (a trailing odd byte is left out).
pub(crate) fn units_from_bytes(bytes: &[u8]) -> Vec<u16> {
    bytes.as_chunks::<2>().0.iter().map(|pair: &[u8; 2]| u16::from_le_bytes(*pair)).collect()
}

/// The text of `units` up to the first NUL (all of it when there is none); invalid UTF-16 is replaced.
pub(crate) fn text_until_nul(units: &[u16]) -> String {
    let end: usize = units.iter().position(|&unit: &u16| unit == 0).unwrap_or(units.len());
    String::from_utf16_lossy(units.get(..end).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Little-endian pairs become units; the text stops at the first NUL, or runs to the end without one.
    #[test]
    fn reads_wide_text() {
        let units: Vec<u16> = units_from_bytes(&[b'h', 0, b'i', 0, 0, 0, b'x', 0, 7]);
        assert_eq!(units, vec![u16::from(b'h'), u16::from(b'i'), 0, u16::from(b'x')]);
        assert_eq!(text_until_nul(&units), "hi");
        assert_eq!(text_until_nul(&units_from_bytes(&[b'o', 0, b'k', 0])), "ok");
    }
}
