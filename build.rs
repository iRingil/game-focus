//! Build script: embeds the icon (drawn by `src/art.rs`), the product name and the manifest into `GameFocus.exe`.
//!
//! The manifest asks for administrator rights (GameFocus closes apps that run with them) and per-monitor DPI.

#[path = "src/art.rs"]
#[allow(dead_code, reason = "the build uses only the drawing, not the colors it does not need")]
mod art;

/// The manifest: administrator rights, per-monitor DPI awareness, Windows 10/11, the modern common controls.
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="requireAdministrator" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
        processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>
"#;

/// Sizes of the images in the exe's icon, in pixels.
const ICON_SIZES: [u32; 5] = [16, 24, 32, 48, 256];

/// Writes the icon and compiles the resources.
fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=src/art.rs");
    // The DLLs the exe imports are looked for in System32 only, not beside it: GameFocus runs as administrator.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    let out_dir: std::path::PathBuf = std::env::var_os("OUT_DIR")
        .map(std::path::PathBuf::from)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "OUT_DIR is not set"))?;
    let icon: std::path::PathBuf = out_dir.join("GameFocus.ico");
    std::fs::write(&icon, ico(&ICON_SIZES, art::BLUE))?;
    winresource::WindowsResource::new()
        .set_icon(&icon.to_string_lossy())
        .set("ProductName", "GameFocus")
        .set("FileDescription", "GameFocus")
        .set_manifest(MANIFEST)
        .compile()
}

/// An `.ico` file holding the reticle in `color` at each of `sizes` (32-bit bitmaps, up to 256 pixels).
fn ico(sizes: &[u32], color: [u8; 4]) -> Vec<u8> {
    // Each image: a BITMAPINFOHEADER, BGRA rows from the bottom, and an all-zero AND mask (alpha decides).
    let images: Vec<Vec<u8>> = sizes.iter().map(|&size: &u32| bitmap(size, &art::reticle(size, color))).collect();
    let header_size: usize = sizes.len().saturating_mul(16).saturating_add(6);
    let mut file: Vec<u8> = Vec::new();
    file.extend_from_slice(&[0, 0, 1, 0]);
    file.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset: usize = header_size;
    for (&size, image) in sizes.iter().zip(&images) {
        // 256 is written as 0 in the one-byte width and height.
        let side: u8 = if size >= 256 { 0 } else { size as u8 };
        file.extend_from_slice(&[side, side, 0, 0]);
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&32u16.to_le_bytes());
        file.extend_from_slice(&(image.len() as u32).to_le_bytes());
        file.extend_from_slice(&(offset as u32).to_le_bytes());
        offset = offset.saturating_add(image.len());
    }
    for image in images {
        file.extend_from_slice(&image);
    }
    file
}

/// The `.ico` bitmap of an RGBA image `size` × `size`.
fn bitmap(size: u32, rgba: &[u8]) -> Vec<u8> {
    let mask_row: usize = (size as usize).div_ceil(32).saturating_mul(4);
    let mut image: Vec<u8> = Vec::new();
    image.extend_from_slice(&40u32.to_le_bytes());
    image.extend_from_slice(&size.to_le_bytes());
    // The height counts the colors and the mask.
    image.extend_from_slice(&size.saturating_mul(2).to_le_bytes());
    image.extend_from_slice(&1u16.to_le_bytes());
    image.extend_from_slice(&32u16.to_le_bytes());
    image.extend_from_slice(&[0; 24]);
    let row_bytes: usize = (size as usize).saturating_mul(4);
    let rows: Vec<&[u8]> = rgba.chunks_exact(row_bytes.max(1)).collect();
    for row in rows.into_iter().rev() {
        for &[red, green, blue, alpha] in row.as_chunks::<4>().0 {
            image.extend_from_slice(&[blue, green, red, alpha]);
        }
    }
    image.extend(std::iter::repeat_n(0, mask_row.saturating_mul(size as usize)));
    image
}
