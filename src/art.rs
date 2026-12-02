//! The GameFocus icon, drawn in code: a focus reticle (a ring, four ticks and a dot) in one color.
//!
//! Used at run time for the window and the tray, and by `build.rs` for the exe's `.ico`; so it needs nothing but std.

/// Color of the reticle while Auto mode waits for a game (RGBA).
pub(crate) const BLUE: [u8; 4] = [0x4C, 0x9A, 0xFF, 0xFF];

/// Color of the reticle while the background apps are closed (RGBA).
pub(crate) const GREEN: [u8; 4] = [0x3F, 0xC2, 0x5A, 0xFF];

/// Color of the reticle in Manual mode (RGBA).
pub(crate) const GRAY: [u8; 4] = [0xA0, 0xA8, 0xB4, 0xFF];

/// Samples per pixel side for smooth edges.
const SUPERSAMPLING: u32 = 4;

/// The reticle `size` × `size` pixels in `color`, as RGBA rows from the top.
pub(crate) fn reticle(size: u32, color: [u8; 4]) -> Vec<u8> {
    let side: f32 = size as f32;
    let center: f32 = side / 2.0;
    // Shapes in fractions of the size: the ring, its ticks, the dot.
    let ring_radius: f32 = side * 0.34;
    let ring_half_width: f32 = (side * 0.06).max(0.75);
    let tick_inner: f32 = side * 0.22;
    let tick_outer: f32 = side * 0.49;
    let tick_half_width: f32 = (side * 0.045).max(0.6);
    let dot_radius: f32 = (side * 0.09).max(1.0);
    let samples: f32 = (SUPERSAMPLING * SUPERSAMPLING) as f32;
    let mut pixels: Vec<u8> = Vec::with_capacity(size.saturating_mul(size).saturating_mul(4) as usize);
    for row in 0..size {
        for column in 0..size {
            let mut covered: u32 = 0;
            for sub_row in 0..SUPERSAMPLING {
                for sub_column in 0..SUPERSAMPLING {
                    let x: f32 = column as f32 + (sub_column as f32 + 0.5) / SUPERSAMPLING as f32 - center;
                    let y: f32 = row as f32 + (sub_row as f32 + 0.5) / SUPERSAMPLING as f32 - center;
                    let distance: f32 = x.hypot(y);
                    let on_ring: bool = (distance - ring_radius).abs() <= ring_half_width;
                    let on_tick: bool = (x.abs() <= tick_half_width && (tick_inner..=tick_outer).contains(&y.abs()))
                        || (y.abs() <= tick_half_width && (tick_inner..=tick_outer).contains(&x.abs()));
                    let on_dot: bool = distance <= dot_radius;
                    if on_ring || on_tick || on_dot {
                        covered = covered.saturating_add(1);
                    }
                }
            }
            let [red, green, blue, alpha] = color;
            let coverage: f32 = covered as f32 / samples;
            pixels.extend_from_slice(&[red, green, blue, (f32::from(alpha) * coverage).round() as u8]);
        }
    }
    pixels
}
