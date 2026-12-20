// SPDX-License-Identifier: AGPL-3.0-or-later

//! Embeds the built web client (`web/dist`) into the binary. When the web
//! client has not been built (a Rust-only checkout or CI job), a small page
//! explains how to build it, so the server still compiles and runs.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let dist = env::var_os("RT_WEB_DIST")
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest.join("../../web/dist"));
    println!("cargo:rerun-if-env-changed=RT_WEB_DIST");
    // Cargo treats a missing path as always changed, which would rebuild
    // this crate on every cargo command in a checkout without the web
    // build. Until `dist` exists, watch its parent: building the client
    // creates `dist` there, which counts as a change.
    let watched = if dist.exists() {
        dist.clone()
    } else {
        dist.parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| dist.clone())
    };
    println!("cargo:rerun-if-changed={}", watched.display());
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());

    let mut files = Vec::new();
    if dist.join("index.html").is_file() {
        collect(&dist, &dist, &mut files);
    } else {
        let placeholder = out.join("placeholder.html");
        fs::write(&placeholder, PLACEHOLDER).unwrap();
        files.push(("index.html".to_string(), placeholder));
    }
    files.sort();

    let mut src = String::from("pub static ASSETS: &[(&str, &[u8])] = &[\n");
    for (rel, path) in &files {
        writeln!(
            src,
            "    ({rel:?}, include_bytes!({:?})),",
            path.canonicalize().unwrap().display().to_string()
        )
        .unwrap();
    }
    src.push_str("];\n");
    fs::write(out.join("web_assets.rs"), src).unwrap();
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(root, &path, out);
        } else {
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, path));
        }
    }
}

const PLACEHOLDER: &str = "<!doctype html><meta charset=utf-8><title>RustyTavern</title>\
<body style=\"font:16px system-ui;background:#15171d;color:#d8dae0;padding:2em\">\
<h1>RustyTavern</h1><p>The server is running, but this build has no web interface. \
Build it with <code>npm --prefix web ci</code> and <code>npm --prefix web run build</code>, \
then build the server again.</p></body>";
