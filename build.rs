//! Build script: embeds the icon (the artwork in `assets/icon`, small sizes drawn by `src/art.rs`), the product
//! name and the manifest into `GameFocus.exe`.
//!
//! The manifest asks for administrator rights (GameFocus closes apps that run with them) and per-monitor DPI.

#[path = "src/ui/art.rs"]
#[allow(dead_code, reason = "the build uses only the brand drawing, not the state colors")]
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

/// Sizes of the exe icon's images drawn in code (the artwork turns to mush this small), in pixels.
const DRAWN_SIZES: [u32; 5] = [16, 20, 24, 32, 40];

/// Sizes of the exe icon's images taken from the artwork (`assets/icon/gamefocus-<size>.png`), in pixels.
const ARTWORK_SIZES: [u32; 5] = [48, 64, 96, 128, 256];

/// Writes the icon and compiles the resources.
fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=src/art.rs");
    println!("cargo:rerun-if-changed=assets/icon");
    // The DLLs the exe imports are looked for in System32 only, not beside it: GameFocus runs as administrator.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    let out_dir: std::path::PathBuf = std::env::var_os("OUT_DIR")
        .map(std::path::PathBuf::from)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "OUT_DIR is not set"))?;
    // 1. The images: small ones drawn, large ones from the artwork.
    let mut images: Vec<(u32, Vec<u8>)> =
        DRAWN_SIZES.iter().map(|&size: &u32| (size, bitmap(size, &art::emblem(size, art::BRAND)))).collect();
    for size in ARTWORK_SIZES {
        images.push((size, std::fs::read(format!("assets/icon/gamefocus-{size}.png"))?));
    }
    // 2. The .ico and the resources.
    let icon: std::path::PathBuf = out_dir.join("GameFocus.ico");
    std::fs::write(&icon, ico(&images))?;
    winresource::WindowsResource::new()
        .set_icon(&icon.to_string_lossy())
        .set("ProductName", "GameFocus")
        .set("FileDescription", "GameFocus")
        .set_manifest(MANIFEST)
        .compile()
}

/// An `.ico` file of `images`: (size in pixels, the image as a 32-bit bitmap or a PNG file), up to 256 pixels.
fn ico(images: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let header_size: usize = images.len().saturating_mul(16).saturating_add(6);
    let mut file: Vec<u8> = Vec::new();
    file.extend_from_slice(&[0, 0, 1, 0]);
    file.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset: usize = header_size;
    for (size, image) in images {
        // 256 is written as 0 in the one-byte width and height.
        let side: u8 = if *size >= 256 { 0 } else { *size as u8 };
        file.extend_from_slice(&[side, side, 0, 0]);
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&32u16.to_le_bytes());
        file.extend_from_slice(&(image.len() as u32).to_le_bytes());
        file.extend_from_slice(&(offset as u32).to_le_bytes());
        offset = offset.saturating_add(image.len());
    }
    for (_, image) in images {
        file.extend_from_slice(image);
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
