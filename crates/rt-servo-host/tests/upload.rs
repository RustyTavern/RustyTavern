// SPDX-License-Identifier: AGPL-3.0-or-later
#![cfg(target_os = "linux")]

//! A file from the file picker must reach the server. Servo panics on such a
//! request body, which froze the window (src/upload.js). Needs a display and
//! `xdotool`, so it only runs when asked:
//! `xvfb-run -a cargo test --test upload -- --ignored`

mod common;

use std::process::Command;
use std::time::Duration;

/// One big file input. It sends the file with fetch, as the web client does,
/// first without a type of its own and then with one.
const PAGE: &str = r#"<!doctype html><head><title>t</title></head>
<input type=file style="position:fixed;inset:0;width:100%;height:100%">
<script>
document.querySelector('input').onchange = async (e) => {
  const body = e.target.files[0];
  await fetch('/plain', { method: 'POST', body });
  await fetch('/typed', { method: 'POST', body, headers: { 'content-type': 'text/x-own' } });
};
</script>"#;

#[test]
#[ignore = "needs a display and xdotool"]
fn a_picked_file_is_uploaded() {
    let (url, uploads) = common::serve(PAGE);
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir(&home).unwrap();
    // Large enough that Servo reads it in many pieces, and not text.
    let bytes: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(home.join("preset.json"), &bytes).unwrap();

    let window = common::Window::open(&url, dir.path(), &home, &[]);
    // A click on the page opens the picker, which lists only this file.
    let pick = "search --sync --onlyvisible --class rustytavern-servo windowfocus --sync \
                mousemove 300 300 sleep 0.3 click 1 sleep 2 key Return";
    let picked = Command::new("xdotool")
        .args(pick.split(' '))
        .status()
        .expect("xdotool is installed");
    assert!(picked.success());

    let got: Vec<_> = (0..2)
        .map_while(|_| uploads.recv_timeout(Duration::from_secs(10)).ok())
        .collect();
    window.quit();
    let got: Vec<_> = got
        .iter()
        .map(|u| (u.path.as_str(), u.content_type.as_str(), u.body == bytes))
        .collect();
    assert_eq!(
        got,
        [
            ("/plain", "application/json", true),
            ("/typed", "text/x-own", true),
        ]
    );
}
