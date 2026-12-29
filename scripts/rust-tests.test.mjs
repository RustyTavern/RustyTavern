// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { posix } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { answerOf } from "./pr-fixture.mjs";
import { CAN_SKIP, reads, untouched, workspace } from "./rust-tests.mjs";

const root = new URL("../", import.meta.url);
const crates = workspace(fileURLToPath(root));
const skipped = (...files) => untouched(files, crates);

test("only crates the change cannot reach are left out", () => {
  assert.deepEqual(skipped("crates/rt-server/src/lib.rs"), CAN_SKIP);
  assert.deepEqual(skipped("crates/rt-server/src/lib.rs", "docs/extensions.md", "e2e/a.ts", "web/src/lib/app.svelte.ts"), CAN_SKIP);
  assert.deepEqual(skipped("crates/rt-engine/src/lib.rs"), ["rt-store", "rt-interop", "rt-ext"]);
  assert.deepEqual(skipped("crates/rt-interop/tests/st_chats.rs", "crates/rt-server/src/lib.rs"), ["rt-store", "rt-ext", "rt-engine"]);
  assert.deepEqual(skipped("crates/rt-gen/src/lib.rs"), ["rt-store", "rt-interop"]);
  assert.deepEqual(skipped("crates/rt-prompt/src/lib.rs"), ["rt-store", "rt-ext"]);
  // The other three depend on both of these.
  assert.deepEqual(skipped("crates/rt-store/migrations/0001_init.sql"), []);
  assert.deepEqual(skipped("crates/rt-core/src/lib.rs"), []);
});

test("everything is tested when in doubt", () => {
  for (const file of [
    "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "crates/rt-server/Cargo.toml", "crates/rt-new/src/lib.rs", "crates/rt-servo-host/src/main.rs", "crates/README.md",
    "extensions/card-creator/main.js", "catalog/extensions.json", "sdk/server/wit/extension.wit", "web/src/app.css", "perf/baseline.json",
    ".github/workflows/ci.yml", "scripts/rust-tests.mjs", "scripts/rust-needed.mjs", "scripts/pr-changes.mjs", "a-new-folder/file.txt",
  ]) {
    assert.deepEqual(skipped("crates/rt-server/src/lib.rs", file), [], file);
  }
  assert.deepEqual(skipped(), [], "no files is not an answer");
  assert.deepEqual(skipped("docs/extensions.md"), [], "nothing Rust reads is not an answer");
});

test("a dependency counts through other crates", () => {
  const graph = new Map([["rt-store", ["b"]], ["b", ["c"]], ["c", ["b"]], ["d", []]]);
  assert.deepEqual([...reads("rt-store", graph)], ["rt-store", "b", "c"]);
  assert.deepEqual(untouched(["crates/c/src/lib.rs"], graph), []);
  assert.deepEqual(untouched(["crates/d/src/lib.rs"], graph), ["rt-store"]);
});

test("the crates that can be left out exist, and they and what they depend on read no file of another crate", () => {
  const git = (...args) => execFileSync("git", args, { cwd: fileURLToPath(root), encoding: "utf8" }).split("\0").filter(Boolean);
  const named = (file, source) => [...source.matchAll(/"([^"\\\n]+)"/g)].flatMap(([, text]) => {
    if (text.startsWith("crates/")) return [text];
    const up = text.replace(/^\//, "");
    if (!up.startsWith("../")) return [];
    // `include_str!` starts at the file, CARGO_MANIFEST_DIR at the crate.
    return [posix.dirname(file), file.split("/").slice(0, 2).join("/")].map((from) => posix.join(from, up));
  }).flatMap((path) => path.match(/^crates\/([^/]+)/)?.[1] ?? []);
  // The search itself works.
  for (const source of ['include_str!("../../b/x.txt")', 'concat!(env!("CARGO_MANIFEST_DIR"), "/../b/x.txt")', 'root.join("crates/b/x.txt")']) {
    assert.ok(named("crates/a/src/lib.rs", source).includes("b"), source);
  }
  for (const crate of CAN_SKIP) {
    assert.ok(crates.has(crate), crate);
    const known = reads(crate, crates);
    for (const file of git("ls-files", "-z", ...[...known].map((one) => `crates/${one}/*.rs`))) {
      for (const other of named(file, readFileSync(new URL(file, root), "utf8"))) {
        assert.ok(known.has(other) || !crates.has(other), `${file} reads a file of ${other}, which ${crate} does not depend on: take ${crate} out of CAN_SKIP in scripts/rust-tests.mjs`);
      }
    }
  }
});

test("the script answers from the merge commit, and tests everything when it cannot", () => {
  const manifest = (name, deps = "") => `[package]\nname = "${name}"\nversion = "0.0.0"\nedition = "2024"\n\n[dev-dependencies]\n${deps}`;
  const base = {
    "Cargo.toml": '[workspace]\nresolver = "3"\nmembers = ["crates/*"]\n',
    "crates/rt-store/Cargo.toml": manifest("rt-store"),
    "crates/rt-store/src/lib.rs": "",
    "crates/rt-ext/Cargo.toml": manifest("rt-ext", 'rt-gen = { path = "../rt-gen" }\n'),
    "crates/rt-ext/src/lib.rs": "",
    "crates/rt-gen/Cargo.toml": manifest("rt-gen"),
    "crates/rt-gen/src/lib.rs": "",
  };
  const change = ({ write }) => write("crates/rt-gen/src/lib.rs", "// new\n");
  assert.equal(answerOf("rust-tests.mjs", change, { base }).output, "exclude=--exclude rt-store\n");
  for (const options of [{ base, merge: false }, {}]) {
    const { output, log } = answerOf("rust-tests.mjs", change, options);
    assert.equal(output, "exclude=\n");
    assert.match(log, /::warning::/);
  }
});

test("the test jobs leave crates out only on a pull request, and only what the script names", () => {
  const ci = readFileSync(new URL(".github/workflows/ci.yml", root), "utf8");
  assert.equal(ci.split("node scripts/rust-tests.mjs").length, 2);
  assert.match(ci, /id: tests\n\s+if: github\.event_name == 'pull_request' && steps\.changed\.outputs\.run != 'false'\n\s+continue-on-error: true\n\s+run: node scripts\/rust-tests\.mjs\n\s+- run: cargo test --workspace --locked \$\{\{ steps\.tests\.outputs\.exclude \}\}\n/);
});
