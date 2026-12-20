// SPDX-License-Identifier: AGPL-3.0-or-later

//! Builds the migration list from the files in `migrations/`, so adding a
//! migration touches no shared Rust file and two branches that each add one
//! only differ by file name. Numbers must run 1..=n with no gaps or repeats;
//! `scripts/sync-main` renumbers a branch's new migration after main moves.

use std::{env, fs, path::Path};

fn main() {
    let dir = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("migrations");
    println!("cargo:rerun-if-changed={}", dir.display());

    let mut found: Vec<(u32, String, String)> = Vec::new();
    for entry in fs::read_dir(&dir).expect("read migrations/") {
        let file = entry.unwrap().file_name().into_string().unwrap();
        let Some(stem) = file.strip_suffix(".sql") else {
            continue;
        };
        let (num, name) = stem
            .split_once('_')
            .unwrap_or_else(|| panic!("migration {file}: name it NNNN_name.sql"));
        let version: u32 = num
            .parse()
            .unwrap_or_else(|_| panic!("migration {file}: name it NNNN_name.sql"));
        found.push((version, name.to_owned(), file));
    }
    found.sort();

    for (i, (version, _, file)) in found.iter().enumerate() {
        let expected = i as u32 + 1;
        assert!(
            *version == expected,
            "migration {file} should be number {expected}: numbers must run 1..=n with no gaps \
             or repeats. After merging main, run scripts/sync-main to renumber this branch's \
             new migration."
        );
    }

    let mut out = String::from("&[\n");
    for (version, name, file) in &found {
        let path = dir.join(file);
        out.push_str(&format!(
            "    Migration {{ version: {version}, name: {name:?}, sql: include_str!({path:?}) }},\n",
            path = path.display().to_string()
        ));
    }
    out.push(']');
    fs::write(
        Path::new(&env::var("OUT_DIR").unwrap()).join("migrations.rs"),
        out,
    )
    .unwrap();
}
