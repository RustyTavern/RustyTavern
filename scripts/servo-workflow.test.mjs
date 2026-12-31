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

/** The files a Rust source takes in by path. */
const includes = (file, source) =>
  [...source.matchAll(/(?:#\[path\s*=\s*|include(?:_str|_bytes)?!\(\s*)"([^"]+)"/g)].map((m) => posix.join(posix.dirname(file), m[1]));

test("the workflow names every file the Servo window is built from", () => {
  const todo = execFileSync("git", ["ls-files", "-z", "crates/rt-servo-host/*.rs"], { cwd: fileURLToPath(root), encoding: "utf8" }).split("\0").filter(Boolean);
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
