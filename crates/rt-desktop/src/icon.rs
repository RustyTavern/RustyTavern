// SPDX-License-Identifier: AGPL-3.0-or-later

//! The app icon: the talking tankard, a 64 px copy of `web/public/icon-512.png`
//! embedded in the binary and decoded once for the tray and the window.

pub(crate) const SIZE: u32 = 64;

const PNG: &[u8] = include_bytes!("icon-64.png");

/// RGBA pixels, `SIZE` by `SIZE`, row by row.
pub(crate) fn rgba() -> Vec<u8> {
    image::load_from_memory_with_format(PNG, image::ImageFormat::Png)
        .expect("embedded icon is a valid PNG")
        .into_rgba8()
        .into_raw()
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
