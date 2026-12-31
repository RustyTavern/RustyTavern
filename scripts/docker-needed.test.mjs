// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { dockerNeeded } from "./docker-needed.mjs";
import { answerOf } from "./pr-fixture.mjs";

const answer = (...args) => answerOf("docker-needed.mjs", ...args);

test("changes that cannot break the image alone skip it", () => {
  // Pull request 969.
  assert.equal(dockerNeeded(["e2e/lib/server.ts", "e2e/tests/server-start.spec.ts"]), false);
  for (const file of ["docs/docker.md", "crates/rt-server/src/serve.rs", "web/src/lib/app.svelte.ts", "crates/rt-servo-host/Cargo.toml", "e2e/package-lock.json", "sdk/README.md"]) {
    assert.equal(dockerNeeded([file]), false, file);
  }
});

test("changes to what the image is built from run it", () => {
  for (const file of [
    "Dockerfile", ".dockerignore", "scripts/smoke-image", "scripts/docker-needed.mjs", "scripts/pr-changes.mjs", ".github/workflows/ci.yml", "rust-toolchain.toml",
    "Cargo.toml", "Cargo.lock", "crates/rt-server/Cargo.toml", "crates/rt-store/build.rs", "crates/rt-server/src/main.rs",
    "web/package.json", "web/package-lock.json", "web/vite.config.ts", "sdk/ui/runtime.js",
  ]) {
    assert.equal(dockerNeeded(["docs/docker.md", file]), true, file);
  }
  assert.equal(dockerNeeded([]), true, "no files is not an answer");
});

test("the files come from the merge commit, without what the base gained", () => {
  assert.equal(answer(({ write }) => write("e2e/a.ts", "b\n")).output, "run=false\n");
  assert.equal(answer(({ write }) => write("Dockerfile", "FROM other\n")).output, "run=true\n");
  assert.equal(answer(({ git }) => git("mv", "Dockerfile", "e2e/Dockerfile")).output, "run=true\n", "moved away");
});

test("when the changed files cannot be read, the image is built", () => {
  const { output, log } = answer(({ write }) => write("e2e/a.ts", "b\n"), { merge: false });
  assert.equal(output, "run=true\n");
  assert.match(log, /::warning::/);
});

test("the docker job always reports, and builds unless told not to", () => {
  const ci = readFileSync(new URL("../.github/workflows/ci.yml", import.meta.url), "utf8");
  // A workflow left out by paths leaves its required checks pending.
  assert.doesNotMatch(ci.split(/^jobs:$/m)[0], /^\s+paths(-ignore)?:/m);
  const job = ci.match(/^  docker:\n([^]*?)(?=^  \S)/m)[1];
  // An `if` or `needs` on the job would report it as passed when another job fails.
  assert.doesNotMatch(job, /^    (if|needs):/m);
  const [before, after] = job.split("run: node scripts/docker-needed.mjs\n");
  // Only pull requests ask. A step that is skipped or fails gives no answer.
  assert.match(before, /id: changed\n\s+if: github\.event_name == 'pull_request'\n\s+continue-on-error: true\n\s+$/);
  const steps = after.split(/^      - /m).slice(1);
  assert.equal(steps.length, 3);
  for (const step of steps) assert.match(step, /^\s+if: steps\.changed\.outputs\.run != 'false'$/m);
});
