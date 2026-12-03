//! The GameFocus emblem drawn in code, for sizes where the artwork (`assets/icon`) turns to mush: a reticle (a ring
//! broken by four ticks) around a gamepad.
//!
//! Used at run time for the window and the tray (in the state's color), and by `build.rs` for the small images of the
//! exe's `.ico`; so it needs nothing but std.

/// The artwork's colors: its lime reticle, its blue gamepad, its light buttons.
pub(crate) const BRAND: Palette =
    Palette { reticle: [0x9E, 0xF0, 0x1A, 0xFF], pad: [0x3D, 0x9B, 0xFF, 0xFF], marks: Some([0xE6, 0xEE, 0xF8, 0xFF]) };

/// Samples per pixel side for smooth edges.
const SUPERSAMPLING: u32 = 4;

/// How much the shapes (measured on the artwork, which has wide margins) are enlarged to fill the icon as other icons
/// do: the ticks then end at 0.49 of the side from the center, as in the cropped artwork (`assets/icon`).
const GROWTH: f32 = 1.14;

/// The shapes, in fractions of the icon's side, measured from the center (y down).
mod shape {
    /// Radius of the ring's middle line.
    pub(super) const RING_RADIUS: f32 = 0.35;
    /// Half the ring's width.
    pub(super) const RING_HALF_WIDTH: f32 = 0.024;
    /// Half the gap the ring leaves around each tick.
    pub(super) const RING_GAP: f32 = 0.045;
    /// Where the ticks start, from the center.
    pub(super) const TICK_FROM: f32 = 0.285;
    /// Where the ticks end, from the center.
    pub(super) const TICK_TO: f32 = 0.43;
    /// Half a tick's width.
    pub(super) const TICK_HALF_WIDTH: f32 = 0.022;
    /// Center of the gamepad's upper body.
    pub(super) const BODY_CENTER: (f32, f32) = (0.0, -0.05);
    /// Half the width and height of the gamepad's upper body.
    pub(super) const BODY_HALF: (f32, f32) = (0.235, 0.08);
    /// Corner radius of the upper body.
    pub(super) const BODY_RADIUS: f32 = 0.08;
    /// Where the right grip starts (the left one is mirrored).
    pub(super) const GRIP_FROM: (f32, f32) = (0.165, -0.01);
    /// Where the right grip ends.
    pub(super) const GRIP_TO: (f32, f32) = (0.195, 0.075);
    /// Radius of a grip.
    pub(super) const GRIP_RADIUS: f32 = 0.075;
    /// Center of the buttons (right) and, mirrored, of the d-pad (left).
    pub(super) const CONTROLS: (f32, f32) = (0.125, -0.04);
    /// Half the length of a d-pad arm.
    pub(super) const DPAD_HALF_LENGTH: f32 = 0.06;
    /// Half the width of a d-pad arm.
    pub(super) const DPAD_HALF_WIDTH: f32 = 0.021;
    /// Distance of each button from the buttons' center.
    pub(super) const BUTTON_OFFSET: f32 = 0.046;
    /// Radius of a button.
    pub(super) const BUTTON_RADIUS: f32 = 0.024;
}

/// The colors of an emblem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Palette {
    /// The ring and the ticks.
    pub(crate) reticle: [u8; 4],
    /// The gamepad.
    pub(crate) pad: [u8; 4],
    /// The d-pad and the buttons; `None` cuts them out of the gamepad.
    pub(crate) marks: Option<[u8; 4]>,
}

impl Palette {
    /// One color for everything, the d-pad and buttons cut out: the tray icon in a state's color.
    pub(crate) const fn single(color: [u8; 4]) -> Self {
        Self { reticle: color, pad: color, marks: None }
    }
}

/// What a point of the emblem is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    /// Nothing: transparent.
    Empty,
    /// The ring or a tick.
    Reticle,
    /// The gamepad.
    Pad,
    /// The d-pad or a button.
    Mark,
}

/// The emblem `size` × `size` pixels in `palette`, as RGBA rows from the top.
pub(crate) fn emblem(size: u32, palette: Palette) -> Vec<u8> {
    let side: f32 = size as f32;
    // Thin parts are at least this thick (half, in fractions of the side), so they don't fade away in small icons; in
    // the shapes' own measure, before they are enlarged.
    let min_half: f32 = 0.6 / side / GROWTH;
    let samples: f32 = (SUPERSAMPLING * SUPERSAMPLING) as f32;
    let mut pixels: Vec<u8> = Vec::with_capacity(size.saturating_mul(size).saturating_mul(4) as usize);
    for row in 0..size {
        for column in 0..size {
            // Sums of the samples' colors weighted by their opacity, and of the opacity.
            let mut sum: [f32; 4] = [0.0; 4];
            for sub_row in 0..SUPERSAMPLING {
                for sub_column in 0..SUPERSAMPLING {
                    let x: f32 = (column as f32 + (sub_column as f32 + 0.5) / SUPERSAMPLING as f32) / side - 0.5;
                    let y: f32 = (row as f32 + (sub_row as f32 + 0.5) / SUPERSAMPLING as f32) / side - 0.5;
                    let color: Option<[u8; 4]> = match part(x / GROWTH, y / GROWTH, min_half) {
                        Part::Empty => None,
                        Part::Reticle => Some(palette.reticle),
                        Part::Pad => Some(palette.pad),
                        Part::Mark => palette.marks,
                    };
                    if let Some([red, green, blue, alpha]) = color {
                        let opacity: f32 = f32::from(alpha) / 255.0;
                        sum[0] += f32::from(red) * opacity;
                        sum[1] += f32::from(green) * opacity;
                        sum[2] += f32::from(blue) * opacity;
                        sum[3] += opacity;
                    }
                }
            }
            let [red, green, blue, opacity] = sum;
            if opacity <= 0.0 {
                pixels.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                let channel = |value: f32| -> u8 { (value / opacity).round().clamp(0.0, 255.0) as u8 };
                let alpha: u8 = (opacity / samples * 255.0).round().clamp(0.0, 255.0) as u8;
                pixels.extend_from_slice(&[channel(red), channel(green), channel(blue), alpha]);
            }
        }
    }
    pixels
}

/// What the point (`x`, `y`) is, in fractions of the side from the center; thin parts at least `min_half` thick.
fn part(x: f32, y: f32, min_half: f32) -> Part {
    use shape::*;
    // 1. The ring, broken around the ticks, and the ticks.
    let distance: f32 = x.hypot(y);
    let in_gap: bool = (x.abs() < RING_GAP && y.abs() > TICK_FROM) || (y.abs() < RING_GAP && x.abs() > TICK_FROM);
    let on_ring: bool = (distance - RING_RADIUS).abs() <= RING_HALF_WIDTH.max(min_half) && !in_gap;
    let tick_half: f32 = TICK_HALF_WIDTH.max(min_half);
    let along: std::ops::RangeInclusive<f32> = TICK_FROM..=TICK_TO;
    let on_tick: bool =
        (x.abs() <= tick_half && along.contains(&y.abs())) || (y.abs() <= tick_half && along.contains(&x.abs()));
    if on_ring || on_tick {
        return Part::Reticle;
    }
    // 2. The gamepad: an upper body and two grips (the left side mirrors the right).
    let mirrored: f32 = x.abs();
    let body: f32 = rounded_box(x - BODY_CENTER.0, y - BODY_CENTER.1, BODY_HALF, BODY_RADIUS);
    let grip: f32 = capsule((mirrored, y), GRIP_FROM, GRIP_TO, GRIP_RADIUS);
    if body.min(grip) > 0.0 {
        return Part::Empty;
    }
    // 3. The d-pad on the left, the buttons on the right.
    let (cx, cy): (f32, f32) = (mirrored - CONTROLS.0, y - CONTROLS.1);
    let mark: bool = if x < 0.0 {
        let arm: f32 = DPAD_HALF_WIDTH.max(min_half);
        (cx.abs() <= DPAD_HALF_LENGTH && cy.abs() <= arm) || (cy.abs() <= DPAD_HALF_LENGTH && cx.abs() <= arm)
    } else {
        let radius: f32 = BUTTON_RADIUS.max(min_half);
        [(0.0, -BUTTON_OFFSET), (0.0, BUTTON_OFFSET), (-BUTTON_OFFSET, 0.0), (BUTTON_OFFSET, 0.0)]
            .iter()
            .any(|&(bx, by): &(f32, f32)| (cx - bx).hypot(cy - by) <= radius)
    };
    if mark { Part::Mark } else { Part::Pad }
}

/// Signed distance from (`x`, `y`) to a box centered on the origin with half sizes `half` and corners rounded by
/// `radius` (negative inside).
fn rounded_box(x: f32, y: f32, half: (f32, f32), radius: f32) -> f32 {
    let qx: f32 = x.abs() - half.0 + radius;
    let qy: f32 = y.abs() - half.1 + radius;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius
}

/// Signed distance from `point` to a capsule from `from` to `to` with `radius` (negative inside).
fn capsule(point: (f32, f32), from: (f32, f32), to: (f32, f32), radius: f32) -> f32 {
    let (px, py): (f32, f32) = (point.0 - from.0, point.1 - from.1);
    let (dx, dy): (f32, f32) = (to.0 - from.0, to.1 - from.1);
    let along: f32 = ((px * dx + py * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (px - dx * along).hypot(py - dy * along) - radius
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every size gives a full image with both opaque and transparent pixels.
    #[test]
    fn draws_every_size() {
        for size in [16, 24, 32, 64] {
            let pixels: Vec<u8> = emblem(size, BRAND);
            assert_eq!(pixels.len(), (size * size * 4) as usize);
            let alphas: Vec<u8> = pixels.as_chunks::<4>().0.iter().map(|&[_, _, _, alpha]: &[u8; 4]| alpha).collect();
            assert!(alphas.contains(&0) && alphas.contains(&255), "size {size}");
        }
    }

    /// Writes raw RGBA previews (`emblem-<size>-<palette>.rgba`) into the folder `GAMEFOCUS_PREVIEW`; run by hand:
    /// `cargo test write_previews -- --ignored`.
    #[test]
    #[ignore = "writes files for a look by eye"]
    fn write_previews() {
        let folder: std::path::PathBuf = std::env::var_os("GAMEFOCUS_PREVIEW").expect("GAMEFOCUS_PREVIEW").into();
        let blue: Palette = Palette::single([0x52, 0xAA, 0xFF, 0xFF]);
        let lime: Palette = Palette::single([0x9E, 0xF0, 0x1A, 0xFF]);
        for size in [16, 20, 24, 32, 40, 48, 256] {
            for (name, palette) in [("brand", BRAND), ("blue", blue), ("lime", lime)] {
                std::fs::write(folder.join(format!("emblem-{size}-{name}.rgba")), emblem(size, palette))
                    .expect("written");
            }
        }
    }
}
