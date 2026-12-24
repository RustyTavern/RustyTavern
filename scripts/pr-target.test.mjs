// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from "node:assert/strict";
import { test } from "node:test";
import { isAllowed } from "./pr-target.mjs";

test("only direct fixes and the release go to main", () => {
  for (const ok of ["hotfix/release-token", "release/v0.5.0"]) assert.ok(isAllowed("main", ok), ok);
  for (const bad of ["claude/x", "feat/x", "fix/x", "release/0.5", "dependabot/cargo/x-1.0", "hotfix/", "feat/hotfix/x"]) assert.ok(!isAllowed("main", bad), bad);
});

test("any branch goes to a release branch", () => {
  for (const ok of ["claude/x", "hotfix/x", "dependabot/cargo/x-1.0"]) assert.ok(isAllowed("release/0.5", ok), ok);
});
