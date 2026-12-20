// SPDX-License-Identifier: AGPL-3.0-or-later

//! The app icon, drawn in code so the binary needs no image files or decoder.
//! A placeholder until there is real artwork: a rust-coloured disc with a
//! light ring.

pub(crate) const SIZE: u32 = 64;

/// RGBA pixels, `SIZE` by `SIZE`, row by row.
pub(crate) fn rgba() -> Vec<u8> {
    let mut px = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    let c = (SIZE as f32 - 1.0) / 2.0;
    let outer = SIZE as f32 / 2.0;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt();
            // One pixel of soft edge keeps the disc from looking jagged.
            let alpha = (outer - d).clamp(0.0, 1.0);
            let ring = (d - outer * 0.62).abs() < outer * 0.09;
            let (r, g, b) = if ring {
                (0xF5, 0xE6, 0xD3)
            } else {
                (0xB7, 0x41, 0x0E)
            };
            px.extend_from_slice(&[r, g, b, (alpha * 255.0) as u8]);
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_is_square_with_transparent_corners() {
        let px = rgba();
        assert_eq!(px.len(), (SIZE * SIZE * 4) as usize);
        assert_eq!(px[3], 0, "top-left corner is transparent");
        let mid = ((SIZE / 2) * SIZE + SIZE / 2) as usize * 4;
        assert_eq!(px[mid + 3], 255, "centre is opaque");
    }
}
