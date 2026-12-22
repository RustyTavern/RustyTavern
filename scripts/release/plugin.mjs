// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The local half of the release. main takes changes only through pull
// requests, so nothing is pushed to it: the version bump is committed on top of
// main, semantic-release tags that commit, and it goes to a release/vX.Y.Z
// branch whose pull request brings it back to main.
import { execFileSync } from "node:child_process";
import { appendFileSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { generateNotes as writeNotes } from "@semantic-release/release-notes-generator";
import { setVersion, updateChangelog } from "./set-version.mjs";

const run = (cwd, command, args, env) => execFileSync(command, args, { cwd, env, encoding: "utf8" }).trim();

export function verifyConditions(_config, { cwd, env }) {
  const [latest] = run(cwd, "git", ["tag", "--list", "v*", "--sort=-v:refname"], env).split("\n");
  if (!latest) return;
  try {
    run(cwd, "git", ["merge-base", "--is-ancestor", latest, "HEAD"], env);
  } catch {
    // Without this, the next run would compute the same version again.
    throw new Error(`${latest} is not on main yet. Merge the pull request from release/${latest} (merge commit), then run this again.`);
  }
}

export async function generateNotes(config, context) {
  const { cwd, env, lastRelease, commits } = context;
  // One entry per pull request: what landed on main itself, not every commit inside it.
  const range = lastRelease?.gitHead ? `${lastRelease.gitHead}..HEAD` : "HEAD";
  const own = new Set(run(cwd, "git", ["rev-list", "--first-parent", range], env).split("\n"));
  // A breaking change is listed wherever it sits: the notes must say when one does.
  const breaking = /^\w+(\([^)]*\))?!:|^BREAKING[ -]CHANGE:/m;
  const listed = commits.filter((c) => own.has(c.hash) || breaking.test(c.message));
  return writeNotes({ preset: "conventionalcommits", ...config }, { ...context, commits: listed });
}

export function prepare(_config, { cwd, env, nextRelease: { version, notes } }) {
  const files = setVersion(cwd, version);
  const path = join(cwd, "CHANGELOG.md");
  const date = new Date().toISOString().slice(0, 10);
  writeFileSync(path, updateChangelog(readFileSync(path, "utf8"), version, date, notes));
  run(cwd, "git", ["add", "CHANGELOG.md", ...files], env);
  run(cwd, "git", ["commit", "-q", "-m", `chore(release): ${version}`], env);
}

export function publish(_config, { cwd, env, logger, nextRelease: { gitTag, version } }) {
  const branch = `release/${gitTag}`;
  run(cwd, "git", ["push", "-q", "origin", `HEAD:refs/heads/${branch}`], env);
  // A tag pushed with GITHUB_TOKEN starts no workflow; a dispatch does.
  run(cwd, "gh", ["workflow", "run", "release.yml", "--ref", gitTag], env);

  const repo = env.GITHUB_REPOSITORY;
  const title = `chore(release): ${version}`;
  const body = `Brings the ${gitTag} version and changelog back to main. Merge with a merge commit, never squash: the tag must stay reachable.`;
  let next = `Open the pull request and merge it (merge commit): https://github.com/${repo}/compare/main...${branch}?expand=1`;
  // A pull request opened with GITHUB_TOKEN gets no CI run, so it takes the release app's token.
  if (env.RELEASE_TOKEN) {
    const gh = { ...env, GH_TOKEN: env.RELEASE_TOKEN };
    const url = run(cwd, "gh", ["pr", "create", "--base", "main", "--head", branch, "--title", title, "--body", body], gh);
    run(cwd, "gh", ["pr", "merge", url, "--auto", "--merge"], gh);
    next = `${url} merges when its checks pass.`;
  }
  const summary = `## ${gitTag}\n\nThe Release workflow is building the draft release.\n\n${next}\n`;
  if (env.GITHUB_STEP_SUMMARY) appendFileSync(env.GITHUB_STEP_SUMMARY, summary);
  logger.log(summary);
}
