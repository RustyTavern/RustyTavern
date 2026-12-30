// SPDX-License-Identifier: AGPL-3.0-or-later
// The virtual machines themselves need KVM, so only what runs without them is
// tested here: the script starts, and it refuses wrong input before any work.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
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

test("upgrade refuses a file that is not a Linux archive", () => {
  const { status, stderr } = run("upgrade", script);
  assert.equal(status, 2);
  assert.match(stderr, /not a Linux x86_64 release archive/);
});

test("reset and the like need a machine by name", () => {
  for (const command of ["start", "screen", "stop", "rollback", "reset"]) {
    const { status, stderr } = run(command);
    assert.equal(status, 2, command);
    assert.match(stderr, new RegExp(`name the machine to ${command}`));
  }
});

test("status works before any kept machine exists", () => {
  const dir = mkdtempSync(join(tmpdir(), "vm-test-"));
  try {
    const { status, stdout } = run("--dir", dir, "status");
    assert.equal(status, 0);
    assert.match(stdout, /^void +not made yet$/m);
  } finally {
    rmSync(dir, { recursive: true });
  }
});

// The comparison that decides whether an upgrade lost something.
function lost(before, after) {
  const code = `
import json, sys
from importlib.machinery import SourceFileLoader
from importlib.util import module_from_spec, spec_from_loader
sys.dont_write_bytecode = True
loader = SourceFileLoader("vm_test", sys.argv[1])
module = module_from_spec(spec_from_loader("vm_test", loader))
loader.exec_module(module)
print(json.dumps(module.lost(*json.load(sys.stdin))))`;
  const done = spawnSync("python3", ["-c", code, script], { encoding: "utf8", input: JSON.stringify([before, after]) });
  assert.equal(done.status, 0, done.stderr);
  return JSON.parse(done.stdout);
}

test("an upgrade may add things", () => {
  const before = { characters: { 1: { fields: { name: "Ann" } } }, settings: {} };
  const after = { characters: { 1: { fields: { name: "Ann", new_field: "" } }, 2: {} }, settings: { a: 1 } };
  assert.deepEqual(lost(before, after), []);
});

test("an upgrade may not lose or change things", () => {
  const before = { characters: { 1: {} }, chats: { 1: { messages: [{ id: 1, text: "a" }, { id: 2, text: "b" }] } }, settings: { a: 1 } };
  const after = { characters: {}, chats: { 1: { messages: [{ id: 1, text: "a" }, { id: 2, text: "" }] } }, settings: { a: 2 } };
  assert.deepEqual(lost(before, after), ["characters > 1 is gone", "chats > 1 > messages > 2 > text changed", "settings > a changed"]);
  const short = { chats: { 1: { messages: [{ id: 1, text: "a" }] } } };
  assert.deepEqual(lost({ chats: before.chats }, short), ["chats > 1 > messages changed"]);
});
