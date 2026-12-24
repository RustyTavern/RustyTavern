#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Refuses a pull request into main unless it is the release or a direct fix.
// Work goes to a release branch, so any other one is a mistake.
//
//   node scripts/pr-target.mjs <base> <head>
import { realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";

export const isAllowed = (base, head) => base !== "main" || /^(hotfix\/.|release\/v\d)/.test(head);

function main([base, head]) {
  if (!base || !head) {
    console.error("usage: pr-target.mjs <base> <head>");
    process.exit(1);
  }
  if (isAllowed(base, head)) return;
  console.error(
    [
      `Pull request from ${head} into main: only hotfix/... and release/v... branches go there.`,
      "Change its base to the open release branch, then merge that branch in and push: the push clears this result.",
      "If it has to go straight to main, the owner has to agree first, and it needs a hotfix/... branch.",
    ].join("\n"),
  );
  process.exit(1);
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) main(process.argv.slice(2));
