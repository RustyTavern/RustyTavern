// SPDX-License-Identifier: AGPL-3.0-or-later
#![cfg(target_os = "linux")]

//! Icons must have the color of the text around them. Servo draws them black
//! (src/icons.js). It reports the right color while it does, so these compare
//! pixels. They need a display, `xdotool` and ImageMagick, so they only run
//! when asked: `xvfb-run -a cargo test --test icons -- --ignored`

mod common;

use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

type Rgb = [u8; 3];

const RED: Rgb = [224, 48, 48];
const GREEN: Rgb = [48, 224, 48];
const BLUE: Rgb = [48, 128, 255];

/// The windows share one display and would cover each other.
static DISPLAY: Mutex<()> = Mutex::new(());

/// Icons in a row, each a filled square of 40 px, 50 px apart. `icon(n)` is
/// the markup of the one in column `n`.
macro_rules! page {
    ($script:literal) => {
        concat!(
            r#"<!doctype html><style>
body { margin: 0; background: #222; color: rgb(224 48 48); }
span { position: absolute; top: 10px; width: 40px; height: 40px; }
.green, .hover:hover { color: rgb(48 224 48); }
.blue { color: rgb(48 128 255); }
</style><body></body><script>
const icon = (n, more = '') => `<span id="i${n}" style="left:${10 + 50 * n}px" ${more}><svg width="40" height="40" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="24" data-icon="x"><path d="M0 12h24" /></svg></span>`;
const at = (n) => document.getElementById(`i${n}`);
"#,
            $script,
            "</script>"
        )
    };
}

/// The color in the middle of the first `count` icons.
fn colors(count: usize) -> Vec<Rgb> {
    let shot = Command::new("import")
        .args(["-window", "root", "-depth", "8", "-crop"])
        .arg(format!("{}x1+0+30", 50 * count))
        .arg("rgb:-")
        .output()
        .expect("ImageMagick is installed");
    assert!(shot.status.success(), "{shot:?}");
    (0..count)
        .map(|n| {
            let start = 3 * (30 + 50 * n);
            shot.stdout[start..start + 3].try_into().unwrap()
        })
        .collect()
}

fn point_at(x: u32, y: u32) {
    let moved = Command::new("xdotool")
        .args(["mousemove", &x.to_string(), &y.to_string()])
        .status()
        .expect("xdotool is installed");
    assert!(moved.success());
}

/// Opens `page`, does `act`, and expects the icons to get these colors and to
/// keep them.
fn expect(page: &'static str, act: impl FnOnce(), want: &[Rgb]) {
    let _alone = DISPLAY.lock().unwrap_or_else(|e| e.into_inner());
    point_at(600, 600);
    let (url, _) = common::serve(page);
    let dir = tempfile::tempdir().unwrap();
    let window = common::Window::open(&url, dir.path(), Path::new("/nonexistent"), &[]);
    act();
    // Until the colors are right, and then once more: an icon can also vanish
    // after it was drawn.
    let end = Instant::now() + Duration::from_secs(6);
    while colors(want.len()) != want && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_millis(500));
    let got = colors(want.len());
    window.quit();
    assert_eq!(got, want);
}

#[test]
#[ignore = "needs a display"]
fn icons_have_their_text_color_when_the_page_opens() {
    expect(
        page!("document.body.innerHTML = icon(0) + icon(1) + icon(2, 'class=green');"),
        || {},
        &[RED, RED, GREEN],
    );
}

#[test]
#[ignore = "needs a display"]
fn an_icon_follows_the_pointer_and_the_others_stay() {
    expect(
        page!("document.body.innerHTML = icon(0) + icon(1, 'class=hover') + icon(2);"),
        || {
            std::thread::sleep(Duration::from_millis(500));
            point_at(80, 30);
        },
        &[RED, GREEN, RED],
    );
}

#[test]
#[ignore = "needs a display"]
fn a_theme_change_redraws_every_icon() {
    expect(
        page!(
            "document.body.innerHTML = icon(0) + icon(1) + icon(2, 'class=green');
             setTimeout(() => { document.body.className = 'blue'; }, 1000);"
        ),
        || {},
        &[BLUE, BLUE, GREEN],
    );
}

#[test]
#[ignore = "needs a display"]
fn an_icon_that_was_hidden_during_the_change_has_the_new_color() {
    expect(
        page!(
            "document.body.innerHTML = icon(0) + icon(1);
             at(1).style.display = 'none';
             setTimeout(() => { at(1).className = 'blue'; }, 500);
             setTimeout(() => { at(1).style.display = ''; }, 1000);"
        ),
        || {},
        &[RED, BLUE],
    );
}

#[test]
#[ignore = "needs a display"]
fn icons_added_later_have_their_text_color() {
    expect(
        page!(
            "document.body.innerHTML = icon(0);
             setTimeout(() => {
               document.body.insertAdjacentHTML('beforeend', icon(1) + icon(2, 'class=green'));
             }, 1000);"
        ),
        || {},
        &[RED, RED, GREEN],
    );
}

#[test]
#[ignore = "needs a display"]
fn a_color_that_is_not_written_as_rgb_is_drawn() {
    expect(
        page!(
            "document.body.innerHTML =
               icon(0, 'class=mixed') + icon(1, 'class=lch');
             const style = document.createElement('style');
             style.textContent = '.mixed { color: color-mix(in srgb, #f00, #00f) } .lch { color: oklch(1 0 0) }';
             document.head.append(style);"
        ),
        || {},
        &[[128, 0, 128], [255, 255, 255]],
    );
}
