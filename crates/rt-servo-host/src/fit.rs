// SPDX-License-Identifier: AGPL-3.0-or-later

//! The size the window opens at. A window larger than the screen would put
//! its bottom row out of reach. winit does not check that, and neither does
//! every window manager.

use winit::dpi::LogicalSize;

/// The usual size, for screens with room for it.
pub(crate) const USUAL: LogicalSize<f64> = LogicalSize::new(1280.0, 860.0);
pub(crate) const SMALLEST: LogicalSize<f64> = LogicalSize::new(360.0, 480.0);

/// The size to open at, given every connected screen. Before the window is
/// shown nobody can say which screen it opens on, so it has to fit them all.
///
/// Windows does say, and measures the taskbar too: see `win::fit_to_screen`.
/// Wayland tells each window how much room it has, and winit follows that;
/// its screen sizes here are wrong when the scale is not a whole number.
#[cfg(not(windows))]
pub(crate) fn opening_size(event_loop: &winit::event_loop::ActiveEventLoop) -> LogicalSize<f64> {
    #[cfg(target_os = "linux")]
    {
        use winit::platform::wayland::ActiveEventLoopExtWayland;
        if event_loop.is_wayland() {
            return USUAL;
        }
    }
    size_for(
        event_loop
            .available_monitors()
            .map(|m| m.size().to_logical(m.scale_factor())),
    )
}

/// Room for what winit cannot measure: the title bar, panels and the Dock.
#[cfg(any(not(windows), test))]
const KEPT_FREE: LogicalSize<f64> = if cfg!(target_os = "macos") {
    LogicalSize::new(80.0, 140.0)
} else {
    LogicalSize::new(80.0, 100.0)
};

#[cfg(any(not(windows), test))]
fn size_for(screens: impl Iterator<Item = LogicalSize<f64>>) -> LogicalSize<f64> {
    screens
        // A screen that is just being unplugged can report no size.
        .filter(|s| s.width > 0.0 && s.height > 0.0)
        .fold(USUAL, |size, screen| {
            let fit = |size: f64, screen: f64, kept: f64, least: f64| {
                size.min((screen - kept).max(least))
            };
            LogicalSize::new(
                fit(size.width, screen.width, KEPT_FREE.width, SMALLEST.width),
                fit(
                    size.height,
                    screen.height,
                    KEPT_FREE.height,
                    SMALLEST.height,
                ),
            )
        })
}

/// One side of a window, moved and then shortened until it lies within the
/// free part of the screen. Takes and returns the start and the length.
#[cfg(any(windows, test))]
pub(crate) fn within(start: i32, length: i32, free_start: i32, free_length: i32) -> (i32, i32) {
    let length = length.min(free_length);
    let start = start.min(free_start + free_length - length).max(free_start);
    (start, length)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(screens: &[(f64, f64)]) -> (f64, f64) {
        size_for(screens.iter().map(|&s| s.into())).into()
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

    #[test]
    fn a_window_that_fits_stays_where_it_is() {
        assert_eq!(within(100, 860, 0, 1040), (100, 860));
    }

    #[test]
    fn a_window_past_the_edge_moves_before_it_shrinks() {
        assert_eq!(within(300, 860, 0, 1040), (180, 860));
        assert_eq!(within(-50, 860, 0, 1040), (0, 860));
        assert_eq!(within(26, 899, 0, 728), (0, 728));
    }

    #[test]
    fn a_screen_left_of_the_main_one_or_below_a_taskbar_works() {
        assert_eq!(within(-1300, 1296, -1366, 1366), (-1300, 1296));
        assert_eq!(within(-1300, 1400, -1366, 1366), (-1366, 1366));
        assert_eq!(within(0, 899, 48, 720), (48, 720));
    }
}
