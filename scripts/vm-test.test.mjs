// SPDX-License-Identifier: AGPL-3.0-or-later
// The virtual machines themselves need KVM, so only what runs without them is
// tested here: the script starts, and it refuses wrong input before any work.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("vm-test", import.meta.url));
const run = (...args) => spawnSync("python3", [script, ...args], { encoding: "utf8" });

test("lists the machines and stages", () => {
  const { status, stdout } = run("--list");
  assert.equal(status, 0);
  for (const word of ["void", "debian-13", "bare", "desktop", "webkit"]) assert.match(stdout, new RegExp(`^${word} `, "m"));
});

test("refuses a file that is not a Linux archive", () => {
  const { status, stderr } = run(script);
  assert.equal(status, 2);
  assert.match(stderr, /not a Linux x86_64 release archive/);
});

test("refuses a machine it does not know", () => {
  const { status, stderr } = run("--prepare", "nope");
  assert.equal(status, 2);
  assert.match(stderr, /no machine called nope/);
});
