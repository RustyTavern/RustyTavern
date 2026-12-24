// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The parts of cut.mjs that need only git, kept apart so their tests run
// without installing semantic-release.
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { currentVersion, setVersion, updateChangelog } from "./set-version.mjs";

export const isAncestor = (git, a, b) => {
  try {
    git("merge-base", "--is-ancestor", a, b);
    return true;
  } catch {
    return false;
  }
};

/** The newest release tag, or undefined before the first one. */
export const lastTag = (git) => git("tag", "--list", "v*", "--sort=-v:refname").split("\n")[0] || undefined;

/**
 * Why `branch` (checked out at `root`) cannot be released now. An empty list
 * means it can.
 */
export function problems(git, root, branch) {
  const found = [];
  if (branch !== "main" && !/^release\/\d/.test(branch)) {
    found.push(`Releases come from main or a release/<version> branch, not ${branch}.`);
  }
  // The tested commit is what ships, so whatever main has must already be in it.
  if (!isAncestor(git, "origin/main", "HEAD")) {
    found.push(`${branch} does not have everything on main. Run Cut release in merge-main mode, then run this again.`);
  }
  const tag = lastTag(git);
  if (tag) {
    // Without this, the same version would be computed again.
    if (!isAncestor(git, tag, "HEAD")) found.push(`${tag} is not in ${branch} yet. Merge main into it, then run this again.`);
    const version = currentVersion(root);
    if (`v${version}` !== tag) {
      found.push(
        `${branch} is already at ${version} but the last tag is ${tag}. If v${version} was cut and merged, finish it: re-run the failed jobs of the Cut release run that published it.`,
      );
    }
  }
  return found;
}

/**
 * Commits that get a line in the notes: what landed on the branch itself, or
 * on main before it was merged in, not every commit inside a pull request.
 */
export function ownCommits(git, since) {
  const list = (head) => git("rev-list", "--first-parent", since ? `${since}..${head}` : head).split("\n");
  return new Set([...list("HEAD"), ...list("origin/main")].filter(Boolean));
}

export function nextPatch(version) {
  const [major, minor, patch] = version.split(".").map(Number);
  return `${major}.${minor}.${patch + 1}`;
}

/** Commits the version and its changelog on top of HEAD and returns the new SHA. */
export function commitVersion(git, root, version, notes, date = new Date().toISOString().slice(0, 10)) {
  const files = setVersion(root, version);
  const path = join(root, "CHANGELOG.md");
  writeFileSync(path, updateChangelog(readFileSync(path, "utf8"), version, date, notes));
  git("add", "CHANGELOG.md", ...files);
  git("commit", "-q", "-m", `chore(release): ${version}`);
  return git("rev-parse", "HEAD");
}
