#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Checks commit messages (Conventional Commits) and branch names (Conventional
// Branch). The git hooks and CI both run this file, so they cannot disagree.
//
//   node scripts/conventions.mjs message <file>          commit-msg hook
//   node scripts/conventions.mjs branch <name>
//   node scripts/conventions.mjs title <text>            pull request title
import { readFileSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";

export const TYPES = ["feat", "fix", "docs", "style", "refactor", "perf", "test", "build", "ci", "chore", "revert"];
const HEADER = new RegExp(`^(${TYPES.join("|")})(\\([^()]+\\))?!?: \\S.*$`);

const PREFIXES = ["feat", "feature", "fix", "bugfix", "hotfix", "release", "chore", "ai", "claude", "codex", "copilot", "cursor"];
const BRANCH = new RegExp(`^(${PREFIXES.join("|")})/[a-z0-9]+([.-][a-z0-9]+)*$`);
// The 0.2 release branches predate the rule and have open pull requests.
const OLD_BRANCHES = ["main", "0.2/memory", "0.2/group-chat", "0.2/polish"];

export const isHeader = (line) => HEADER.test(line);
export const isBranch = (name) => OLD_BRANCHES.includes(name) || /^merge-up\/\d+\.\d+$/.test(name) || name.startsWith("dependabot/") || BRANCH.test(name);

/** The subject of a commit message file: the first line that is not a comment. */
export function subject(message) {
  return message.split("\n").find((l) => l.trim() && !l.startsWith("#"))?.trimEnd() ?? "";
}

// git writes these itself; the last two are squashed away before a push.
export const isLocalMessage = (line) => isHeader(line) || /^(Merge |fixup! |squash! |amend! )/.test(line);

const HELP = {
  commit: `Use "type(scope): description", type one of: ${TYPES.join(", ")}. Add ! before the colon for a breaking change.`,
  branch: `Use "<prefix>/<lowercase-words-with-hyphens>", prefix one of: ${PREFIXES.join(", ")}. Rename with: git branch -m <new-name>`,
};

function main([command, ...args]) {
  let errors = [];
  if (command === "message") {
    const line = subject(readFileSync(args[0], "utf8"));
    if (line && !isLocalMessage(line)) errors = [`Commit message: ${line}`, HELP.commit];
  } else if (command === "title") {
    if (!isHeader(args[0] ?? "")) errors = [`Pull request title: ${args[0]}`, HELP.commit];
  } else if (command === "branch") {
    if (!isBranch(args[0] ?? "")) errors = [`Branch name: ${args[0]}`, HELP.branch];
  } else {
    errors = ["usage: conventions.mjs message|branch|title <args>"];
  }
  if (errors.length) {
    console.error(errors.join("\n"));
    process.exit(1);
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) main(process.argv.slice(2));
