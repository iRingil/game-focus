//! Icons of exe files, for the lists and the picker: the exe's first icon, as RGBA pixels.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDIBits,
    HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW};

/// Longest path `PrivateExtractIconsW` takes, in UTF-16 units with the NUL.
const MAX_PATH: usize = 260;

/// The first icon of the exe `path`, `size` × `size` pixels, as RGBA rows from the top; `None` when it has none.
pub(crate) fn exe_icon(path: &Path, size: u32) -> Option<Vec<u8>> {
    let mut name: [u16; MAX_PATH] = [0; MAX_PATH];
    let units: Vec<u16> = path.as_os_str().encode_wide().collect();
    if units.len() >= MAX_PATH {
        return None;
    }
    for (slot, unit) in name.iter_mut().zip(units) {
        *slot = unit;
    }
    let side: i32 = i32::try_from(size).ok()?;
    let mut icons: [HICON; 1] = [HICON::default()];
    // SAFETY: `name` is a NUL-terminated path in a buffer of the size the call takes; `icons` has room for one icon.
    let count: u32 = unsafe { PrivateExtractIconsW(&name, 0, side, side, Some(&mut icons), None, 0) };
    let [icon] = icons;
    if count == 0 || count == u32::MAX || icon.is_invalid() {
        return None;
    }
    let pixels: Option<Vec<u8>> = icon_pixels(icon, size);
    // SAFETY: the icon was made by PrivateExtractIconsW above and is not used after this.
    let _ = unsafe { DestroyIcon(icon) };
    pixels
}

/// The pixels of `icon`, `size` × `size`, as RGBA.
fn icon_pixels(icon: HICON, size: u32) -> Option<Vec<u8>> {
    let mut info: ICONINFO = ICONINFO::default();
    // SAFETY: `icon` is a live icon; `info` is a valid out pointer. The bitmaps it returns are deleted below.
    unsafe { GetIconInfo(icon, &raw mut info) }.ok()?;
    // SAFETY: plain call; the DC is deleted below.
    let dc: HDC = unsafe { CreateCompatibleDC(None) };
    let color: Option<Vec<u8>> = bitmap_bgra(dc, info.hbmColor, size);
    let mask: Option<Vec<u8>> = bitmap_bgra(dc, info.hbmMask, size);
    // SAFETY: the DC and the bitmaps were made for this function and are not used after this.
    unsafe {
        let _ = DeleteDC(dc);
        let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
        let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
    }
    let color: Vec<u8> = color?;
    // Icons without an alpha channel take their transparency from the mask (white = transparent).
    let has_alpha: bool = color.as_chunks::<4>().0.iter().any(|&[_, _, _, alpha]: &[u8; 4]| alpha != 0);
    let mask: Vec<u8> = mask.unwrap_or_default();
    let rgba: Vec<u8> = color
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .flat_map(|(index, &[blue, green, red, alpha]): (usize, &[u8; 4])| {
            let alpha: u8 = if has_alpha {
                alpha
            } else {
                let masked: u8 = mask.get(index.saturating_mul(4)).copied().unwrap_or(0);
                u8::MAX.saturating_sub(masked)
            };
            [red, green, blue, alpha]
        })
        .collect();
    Some(rgba)
}

/// The pixels of `bitmap` as 32-bit BGRA rows from the top, `size` × `size`; `None` for a null bitmap.
fn bitmap_bgra(dc: HDC, bitmap: HBITMAP, size: u32) -> Option<Vec<u8>> {
    if bitmap.is_invalid() {
        return None;
    }
    let side: i32 = i32::try_from(size).ok()?;
    let mut header: BITMAPINFO = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).ok()?,
            biWidth: side,
            // Negative: rows from the top.
            biHeight: side.checked_neg()?,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels: Vec<u8> = vec![0; (size as usize).checked_mul(size as usize)?.checked_mul(4)?];
    // SAFETY: `pixels` holds `size` rows of `size` 32-bit pixels, as `header` describes; `dc` and `bitmap` are live.
    let rows: i32 =
        unsafe { GetDIBits(dc, bitmap, 0, size, Some(pixels.as_mut_ptr().cast()), &raw mut header, DIB_RGB_COLORS) };
    (rows > 0).then_some(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Windows exe gives an icon of the asked size with some opaque pixels.
    #[test]
    fn reads_an_exe_icon() {
        let pixels: Vec<u8> = exe_icon(Path::new(r"C:\Windows\System32\charmap.exe"), 32).expect("an icon");
        assert_eq!(pixels.len(), 32 * 32 * 4);
        assert!(pixels.as_chunks::<4>().0.iter().any(|&[_, _, _, alpha]: &[u8; 4]| alpha > 200));
    }
}
