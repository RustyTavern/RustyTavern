// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from "node:assert/strict";
import { test } from "node:test";
import { badCommits, isBranch, isHeader, isLocalMessage, subject } from "./conventions.mjs";

test("commit headers", () => {
  for (const ok of ["feat: a", "fix(sync): b", "feat(api)!: c", "build(deps): Bump x from 1 to 2", "chore(release): 0.2.0"]) assert.ok(isHeader(ok), ok);
  for (const bad of ["Add a thing", "feat:a", "feat : a", "Feat: a", "wip: a", "feat(): a", "feat: "]) assert.ok(!isHeader(bad), bad);
});

test("git's own messages pass locally only", () => {
  assert.ok(isLocalMessage("Merge branch 'main' into feat/x"));
  assert.ok(isLocalMessage("fixup! feat: a"));
  assert.ok(!isHeader("Merge branch 'main' into feat/x"));
  assert.equal(subject("# comment\n\nfix: a\n\nbody"), "fix: a");
});

test("branch names", () => {
  for (const ok of ["main", "feat/group-chat", "claude/project-thread-eeu60o", "release/v0.2.0", "release/0.3-steering", "0.2/polish", "dependabot/npm_and_yarn/web/x-1.0"]) assert.ok(isBranch(ok), ok);
  for (const bad of ["group-chat", "feat/Group", "feat/a_b", "feat/a--b", "feat/-a", "feat/a/b", "0.3/memory", "wip/a"]) assert.ok(!isBranch(bad), bad);
});

test("only commits made on top of the checker are checked", () => {
  const run = (command, ...args) => {
    if (command === "rev-list") return "new\nold\ngood";
    if (command === "cat-file" && args[1].startsWith("old^")) throw new Error("missing");
    if (command === "log") return args.at(-1) === "good" ? "fix: a" : "Untyped";
    return "";
  };
  assert.deepEqual(badCommits("head", ["main"], run), ["new Untyped"]);
});
