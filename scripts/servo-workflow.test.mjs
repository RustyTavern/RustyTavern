// SPDX-License-Identifier: AGPL-3.0-or-later
//
// servo.yml runs only for the files it names, so it has to name every file the
// Servo window is built from.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { posix } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const root = new URL("../", import.meta.url);
const read = (path) => readFileSync(new URL(path, root), "utf8");
const workflow = read(".github/workflows/servo.yml");
const named = [...workflow.match(/paths: &paths\n((?: {6}- .+\n)+)/)[1].matchAll(/- (.+)/g)].map((m) => m[1]);
const covered = (file) => named.some((path) => (path.endsWith("/**") ? file.startsWith(path.slice(0, -2)) : file === path));

const crate = "crates/rt-servo-host";

/** The files a Rust source takes in: by path, and as `mod name;` next to it. */
const includes = (file, source, exists = (path) => existsSync(new URL(path, root))) => {
  const beside = (path) => posix.join(posix.dirname(file), path);
  return [
    // Also inside `cfg_attr`.
    ...[...source.matchAll(/#\[[^\]]*?\bpath\s*=\s*"([^"]+)"/g)].map((m) => beside(m[1])),
    ...[...source.matchAll(/\binclude(?:_str|_bytes)?!\(\s*"([^"]+)"/g)].map((m) => beside(m[1])),
    ...[...source.matchAll(/concat!\(\s*env!\("CARGO_MANIFEST_DIR"\),\s*"([^"]+)"/g)].map((m) => posix.join(crate, m[1])),
    // Inside the crate every file is named already. A file taken in by path looks
    // for its own modules in the folder it is in.
    ...(file.startsWith(`${crate}/`) ? [] : [...source.matchAll(/^(?:pub(?:\([^)]*\))? )?mod (\w+);/gm)].map((m) => (exists(beside(`${m[1]}/mod.rs`)) ? beside(`${m[1]}/mod.rs`) : beside(`${m[1]}.rs`)))),
  ];
};
/** The manifests of the crates in this repository that a Cargo.toml depends on. */
const depends = (toml) => [...toml.matchAll(/\bpath\s*=\s*"([^"]+)"/g)].filter((m) => !m[1].endsWith(".rs")).map((m) => posix.join(crate, m[1], "Cargo.toml"));

test("the search knows the ways to take in a file", () => {
  const nav = "crates/rt-desktop/src/nav.rs";
  const none = () => false;
  for (const [file, source, found] of [
    [`${crate}/src/main.rs`, '#[path = "../../rt-desktop/src/nav.rs"]\nmod nav;', nav],
    [`${crate}/src/main.rs`, '#[cfg_attr(windows, path = "../../rt-desktop/src/nav.rs")]\nmod nav;', nav],
    [`${crate}/src/main.rs`, 'include_str!(\n    "../../rt-desktop/src/nav.rs"\n)', nav],
    [`${crate}/src/main.rs`, 'include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../rt-desktop/src/nav.rs"))', nav],
    [nav, "use std::fs;\nmod helper;", "crates/rt-desktop/src/helper.rs"],
    [nav, "pub(crate) mod helper;", "crates/rt-desktop/src/helper.rs"],
  ]) {
    assert.deepEqual(includes(file, source, none), [found], source);
  }
  assert.deepEqual(includes(nav, "mod tests {\n}", none), []);
  assert.deepEqual(depends('path = "src/main.rs"\nrt-core = { path = "../rt-core" }'), ["crates/rt-core/Cargo.toml"]);
});

test("the workflow names every file the Servo window is built from", () => {
  const todo = execFileSync("git", ["ls-files", "-z", `${crate}/*.rs`], { cwd: fileURLToPath(root), encoding: "utf8" }).split("\0").filter(Boolean);
  todo.push(...depends(read(`${crate}/Cargo.toml`)));
  const seen = new Set();
  while (todo.length) {
    const file = todo.pop();
    if (seen.has(file)) continue;
    seen.add(file);
    assert.ok(existsSync(new URL(file, root)), `${file} does not exist`);
    assert.ok(covered(file), `the Servo window includes ${file}: add it to paths in .github/workflows/servo.yml`);
    if (file.endsWith(".rs")) todo.push(...includes(file, read(file)));
  }
  // The search itself still works.
  for (const file of ["crates/rt-desktop/src/nav.rs", "crates/rt-desktop/src/icon-64.png", "crates/rt-servo-host/src/drop.js"]) assert.ok(seen.has(file), file);
});

test("other changes do not run it", () => {
  for (const file of ["crates/rt-desktop/src/lib.rs", "Cargo.lock", "docs/desktop.md", "web/src/app.css", "crates/rt-servo-host.md"]) assert.equal(covered(file), false, file);
  for (const file of ["crates/rt-servo-host/Cargo.lock", "crates/rt-servo-host/vendor/webdriver/src/lib.rs", "rust-toolchain.toml"]) assert.ok(covered(file), file);
});

test("pushes and pull requests run it for the same files", () => {
  assert.match(workflow, /^ {2}push:\n {4}branches: .+\n {4}paths: \*paths$/m);
});
