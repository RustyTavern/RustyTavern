// SPDX-License-Identifier: AGPL-3.0-or-later

//! The size the system webview window opens at. A window larger than the
//! screen puts its bottom row out of reach, and neither tao nor Windows or
//! macOS shrinks it (#1174). The Servo window has the same rule in
//! `crates/rt-servo-host/src/fit.rs`.

/// Width and height in logical pixels. Plain numbers, so the rules build
/// and are tested on Linux too, where tao is not linked here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Size {
    pub(crate) width: f64,
    pub(crate) height: f64,
}

const fn size(width: f64, height: f64) -> Size {
    Size { width, height }
}

/// The usual size, for screens with room for it.
pub(crate) const USUAL: Size = size(1280.0, 860.0);
pub(crate) const SMALLEST: Size = size(360.0, 480.0);

/// Room for what tao cannot measure: the title bar, the taskbar and the Dock.
pub(crate) const KEPT_FREE: Size = if cfg!(target_os = "macos") {
    size(80.0, 140.0)
} else {
    size(80.0, 100.0)
};

/// The size to open at, given every connected screen. Before the window is
/// shown nobody can say which screen it opens on, so it has to fit them all.
pub(crate) fn size_for(screens: impl Iterator<Item = Size>) -> Size {
    screens
        // A screen that is just being unplugged can report no size.
        .filter(|s| s.width > 0.0 && s.height > 0.0)
        .fold(USUAL, |size, screen| Size {
            width: size
                .width
                .min((screen.width - KEPT_FREE.width).max(SMALLEST.width)),
            height: size
                .height
                .min((screen.height - KEPT_FREE.height).max(SMALLEST.height)),
        })
}

#[cfg(test)]
mod tests {
    use super::{KEPT_FREE, Size, size_for};

    fn size(screens: &[(f64, f64)]) -> (f64, f64) {
        let s = size_for(screens.iter().map(|&(w, h)| Size {
            width: w,
            height: h,
        }));
        (s.width, s.height)
    }

    #[test]
    fn a_large_screen_gets_the_usual_size() {
        assert_eq!(size(&[(1920.0, 1080.0)]), (1280.0, 860.0));
        assert_eq!(size(&[]), (1280.0, 860.0));
        assert_eq!(size(&[(0.0, 0.0)]), (1280.0, 860.0));
    }

    #[test]
    fn a_small_screen_keeps_room_for_panels() {
        for (w, h) in [(1280.0, 800.0), (1366.0, 768.0), (1024.0, 600.0)] {
            let (width, height) = size(&[(w, h)]);
            assert!(width <= w - KEPT_FREE.width, "{width} on {w}");
            assert!(height <= h - KEPT_FREE.height, "{height} on {h}");
        }
    }

    #[test]
    fn the_smallest_of_several_screens_counts() {
        let small = size(&[(1280.0, 800.0)]);
        assert_eq!(size(&[(3840.0, 2160.0), (1280.0, 800.0)]), small);
        assert_eq!(size(&[(1280.0, 800.0), (3840.0, 2160.0)]), small);
    }

    #[test]
    fn never_smaller_than_the_smallest_window() {
        assert_eq!(size(&[(320.0, 240.0)]), (360.0, 480.0));
    }
}
