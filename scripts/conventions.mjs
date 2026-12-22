#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Checks commit messages (Conventional Commits) and branch names (Conventional
// Branch). The git hooks and CI both run this file, so they cannot disagree.
//
//   node scripts/conventions.mjs message <file>          commit-msg hook
//   node scripts/conventions.mjs branch <name>
//   node scripts/conventions.mjs title <text>            pull request title
//   node scripts/conventions.mjs commits <head> <base>...
import { execFileSync } from "node:child_process";
import { readFileSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";

export const TYPES = ["feat", "fix", "docs", "style", "refactor", "perf", "test", "build", "ci", "chore", "revert"];
const HEADER = new RegExp(`^(${TYPES.join("|")})(\\([^()]+\\))?!?: \\S.*$`);

const PREFIXES = ["feat", "feature", "fix", "bugfix", "hotfix", "release", "chore", "ai", "claude", "codex", "copilot", "cursor"];
const BRANCH = new RegExp(`^(${PREFIXES.join("|")})/[a-z0-9]+([.-][a-z0-9]+)*$`);
// The 0.2 integration branches predate the rule and have open pull requests.
const OLD_BRANCHES = ["main", "0.2/memory", "0.2/group-chat", "0.2/polish"];

export const isHeader = (line) => HEADER.test(line);
export const isBranch = (name) => OLD_BRANCHES.includes(name) || name.startsWith("dependabot/") || BRANCH.test(name);

/** The subject of a commit message file: the first line that is not a comment. */
export function subject(message) {
  return message.split("\n").find((l) => l.trim() && !l.startsWith("#"))?.trimEnd() ?? "";
}

// git writes these itself; the last two are squashed away before a push.
export const isLocalMessage = (line) => isHeader(line) || /^(Merge |fixup! |squash! |amend! )/.test(line);

const git = (...args) => execFileSync("git", args, { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }).trim();

/**
 * Commits in `head` and in none of `bases` that break the rule. Merges are
 * skipped, and so is work started before this file existed: a commit is held
 * to the rule only when its parent already has the checker.
 */
export function badCommits(head, bases, run = git) {
  const list = run("rev-list", "--no-merges", head, ...bases.map((b) => `^${b}`));
  return list.split("\n").filter(Boolean).flatMap((hash) => {
    try {
      run("cat-file", "-e", `${hash}^:scripts/conventions.mjs`);
    } catch {
      return [];
    }
    const line = run("log", "-1", "--format=%s", hash);
    return isHeader(line) ? [] : [`${hash.slice(0, 9)} ${line}`];
  });
}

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
  } else if (command === "commits") {
    const bad = badCommits(args[0], args.slice(1));
    if (bad.length) errors = [...bad, HELP.commit, "Reword with: git rebase -i, or git commit --amend for the last one."];
  } else {
    errors = ["usage: conventions.mjs message|branch|title|commits <args>"];
  }
  if (errors.length) {
    console.error(errors.join("\n"));
    process.exit(1);
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) main(process.argv.slice(2));
