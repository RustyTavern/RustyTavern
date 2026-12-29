// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { posix } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { answerOf } from "./pr-fixture.mjs";
import { rustNeeded } from "./rust-needed.mjs";

const answer = (...args) => answerOf("rust-needed.mjs", ...args);
const root = new URL("../", import.meta.url);

test("changes no Rust code reads skip the Rust jobs", () => {
  // Pull request 969.
  assert.equal(rustNeeded(["e2e/lib/server.ts", "e2e/tests/server-start.spec.ts"]), false);
  for (const file of ["docs/extensions.md", "README.md", "web/src/lib/app.svelte.ts", "web/src/lib/i18n/en/chat.ts", "web/package-lock.json", "Dockerfile", ".github/workflows/codeql.yml", "scripts/preflight", "spikes/own-engine/prototype/src/main.rs"]) {
    assert.equal(rustNeeded([file]), false, file);
  }
});

test("changes to what Rust code reads run them", () => {
  for (const file of [
    "crates/rt-core/src/card.rs", "crates/rt-store/migrations/0001_init.sql", "crates/rt-server/README.md", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml",
    ".cargo/config.toml", ".gitattributes", "web/dist/index.html", "web/src/app.css", "web/src/lib/i18n/en/errors.ts", "web/src/lib/api/types.gen.ts",
    "extensions/card-creator/CHANGELOG.md", "catalog/extensions.json", "sdk/ui/package.json", "sdk/server/wit/extension.wit", "perf/baseline.json", "perf/budgets.json",
    "scripts/rust-needed.mjs", "scripts/rust-tests.mjs", "scripts/pr-changes.mjs", ".github/workflows/ci.yml", "a-new-folder/file.txt",
  ]) {
    assert.equal(rustNeeded(["docs/extensions.md", file]), true, file);
  }
  assert.equal(rustNeeded([]), true, "no files is not an answer");
});

/** The files and folders outside `crates/` that a Rust source names. */
function outsidePaths(file, source, tracked) {
  const crate = file.split("/").slice(0, 2).join("/");
  const top = new Set([...tracked].filter((path) => path.includes("/")).map((path) => path.split("/")[0]));
  const found = [];
  for (const [, text] of source.matchAll(/"([^"\\\n]+)"/g)) {
    // Joined to the root of the repository. A bare name is most often a name
    // in someone else's folder, so only paths count.
    if (text.includes("/") && tracked.has(text)) found.push(text);
    // `concat!(env!("CARGO_MANIFEST_DIR"), "/../..")` starts with a slash.
    const up = text.replace(/^\//, "");
    if (!up.startsWith("../")) continue;
    // `include_str!` starts at the file, CARGO_MANIFEST_DIR and wit at the crate.
    for (const from of [posix.dirname(file), crate]) {
      const path = posix.join(from, up);
      if (!path.startsWith("crates/") && (tracked.has(path) || top.has(path.split("/")[0]))) found.push(path);
    }
  }
  return found;
}

test("the search finds files in the root folder and paths joined with concat!", () => {
  const tracked = new Set(["README.md", "Dockerfile", "ARCHITECTURE.md", "docs/themes.md", "crates/rt-core/src/lib.rs"]);
  for (const [source, path] of [
    ['include_str!("../../../README.md")', "README.md"],
    ['include_str!("../../../Dockerfile")', "Dockerfile"],
    ['root.join("../../ARCHITECTURE.md")', "ARCHITECTURE.md"],
    ['include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/themes.md"))', "docs/themes.md"],
  ]) {
    assert.deepEqual(outsidePaths("crates/rt-core/src/lib.rs", source, tracked), [path], source);
    assert.equal(rustNeeded([path]), false, `${path} would have to be added to READ`);
  }
});

test("every file outside crates/ that Rust code names counts as a Rust input", () => {
  const git = (...args) => execFileSync("git", args, { cwd: fileURLToPath(root), encoding: "utf8" }).split("\0").filter(Boolean);
  const tracked = new Set(git("ls-files", "-z"));
  const found = new Set();
  // The Servo window is not in the workspace, so no Rust job compiles it.
  for (const file of git("ls-files", "-z", "crates/*.rs", ":!crates/rt-servo-host")) {
    for (const path of outsidePaths(file, readFileSync(new URL(file, root), "utf8"), tracked)) {
      found.add(path);
      const files = tracked.has(path) ? [path] : [path, `${path}/file`];
      assert.ok(files.some((one) => rustNeeded([one])), `${file} names ${path}: add it to READ in scripts/rust-needed.mjs`);
    }
  }
  // The search itself still works.
  for (const path of ["web/dist", "web/src/app.css", "web/src/lib/i18n/en/errors.ts", "web/src/lib/api/types.gen.ts", "extensions/card-creator/main.js", "catalog/extensions.json", "sdk/ui/package.json", "sdk/server/wit", "perf"]) {
    assert.ok(found.has(path), path);
  }
});

test("the script answers from the merge commit, and runs everything when it cannot", () => {
  assert.equal(answer(({ write }) => write("e2e/a.ts", "b\n")).output, "run=false\n");
  assert.equal(answer(({ write }) => write("web/src/app.css", "b\n")).output, "run=true\n");
  const { output, log } = answer(({ write }) => write("e2e/a.ts", "b\n"), { merge: false });
  assert.equal(output, "run=true\n");
  assert.match(log, /::warning::/);
});

test("the Rust jobs always report, and run unless told not to", () => {
  const ci = readFileSync(new URL(".github/workflows/ci.yml", root), "utf8");
  const job = (name) => ci.match(new RegExp(`^  ${name}:\\n([^]*?)(?=^  \\S|(?![^]))`, "m"))[1];
  for (const [name, count] of [["clippy", 4], ["test", 6], ["perf", 5]]) {
    const text = job(name);
    // An `if` or `needs` on the job would report it as passed when another job fails.
    assert.doesNotMatch(text, /^    (if|needs):/m, name);
    const [before, after] = text.split("run: node scripts/rust-needed.mjs\n");
    // Only pull requests ask. A step that is skipped or fails gives no answer.
    assert.match(before, /id: changed\n\s+if: github\.event_name == 'pull_request'\n\s+continue-on-error: true\n\s+$/, name);
    // The parents of the merge commit are needed to see what changed.
    assert.match(before, /DEPTH: \$\{\{ github\.event_name == 'pull_request' && 2 \|\| 1 \}\}[^]*--depth="\$DEPTH"/, name);
    const steps = after.split(/^      - /m).slice(1);
    assert.equal(steps.length, count, name);
    for (const step of steps) assert.match(step, /^        if: (.* && )?steps\.changed\.outputs\.run != 'false'$/m, name);
  }
  assert.match(job("test-windows"), /^    steps: \*test-steps$/m);
  assert.doesNotMatch(job("test-windows"), /^    (if|needs):/m);
});
