// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { commitVersion, nextPatch, ownCommits, problems } from "./cut-steps.mjs";

/** A repository at 0.1.0, tagged, with `origin/main` at the tag. */
function repo(t) {
  const root = mkdtempSync(join(tmpdir(), "rt-cut-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  // A git hook runs this suite with GIT_DIR set to the real repository.
  const env = Object.fromEntries(Object.entries(process.env).filter(([k]) => !k.startsWith("GIT_")));
  const git = (...args) => execFileSync("git", args, { cwd: root, env, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }).trim();
  git("init", "-q", "-b", "main");
  git("config", "user.name", "t");
  git("config", "user.email", "t@example.com");
  git("config", "commit.gpgsign", "false");
  const crate = '[package]\nname = "rt"\nversion = "0.1.0"\n';
  for (const dir of ["crates/rt-servo-host", "web", "e2e"]) mkdirSync(join(root, dir), { recursive: true });
  for (const dir of ["", "crates/rt-servo-host/"]) {
    writeFileSync(join(root, `${dir}Cargo.toml`), crate);
    writeFileSync(join(root, `${dir}Cargo.lock`), crate);
  }
  for (const dir of ["web", "e2e"]) {
    writeFileSync(join(root, dir, "package.json"), '{"version":"0.1.0"}');
    writeFileSync(join(root, dir, "package-lock.json"), '{"version":"0.1.0","packages":{"":{"version":"0.1.0"}}}');
  }
  writeFileSync(join(root, "CHANGELOG.md"), "# Changelog\n\n## [Unreleased]\n");
  git("add", ".");
  git("commit", "-q", "-m", "chore(release): 0.1.0");
  git("tag", "v0.1.0");
  const commit = (message) => {
    git("commit", "-q", "--allow-empty", "-m", message);
    return git("rev-parse", "HEAD");
  };
  const mainIs = (ref) => git("update-ref", "refs/remotes/origin/main", ref);
  mainIs("HEAD");
  return { root, git, commit, mainIs };
}

test("a release branch that has everything on main can be released", (t) => {
  const { root, git, commit } = repo(t);
  git("checkout", "-q", "-b", "release/0.2");
  commit("feat: a");
  assert.deepEqual(problems(git, root, "release/0.2"), []);
});

test("a release branch behind main is refused", (t) => {
  const { root, git, commit, mainIs } = repo(t);
  commit("fix: only on main");
  mainIs("HEAD");
  git("checkout", "-q", "-b", "release/0.2", "v0.1.0");
  commit("feat: a");
  assert.match(problems(git, root, "release/0.2").join(), /does not have everything on main/);
});

test("other branches are refused", (t) => {
  const { root, git } = repo(t);
  assert.match(problems(git, root, "feat/x").join(), /not feat\/x/);
});

test("a version that was merged but never tagged is finished, not cut again", (t) => {
  const { root, git, mainIs } = repo(t);
  commitVersion(git, root, "0.2.0", "");
  mainIs("HEAD");
  assert.match(problems(git, root, "main").join(), /already at 0\.2\.0 but the last tag is v0\.1\.0/);
});

test("the version commit sits on the released commit and keeps its SHA through a merge commit", (t) => {
  const { root, git, commit } = repo(t);
  const parent = commit("feat: a");
  const sha = commitVersion(git, root, "0.2.0", "## 0.2.0\n\n* a", "2027-01-02");
  assert.equal(git("rev-parse", `${sha}^`), parent);
  assert.equal(git("status", "--porcelain"), "");
  assert.match(readFileSync(join(root, "CHANGELOG.md"), "utf8"), /## \[0\.2\.0\] - 2027-01-02\n\n\* a/);
  git("checkout", "-q", "-b", "merged", "v0.1.0");
  git("merge", "-q", "--no-ff", "-m", "chore(release): 0.2.0 (#1)", sha);
  git("merge-base", "--is-ancestor", sha, "HEAD");
});

test("notes list what landed on the branch and on main, not commits inside a pull request", (t) => {
  const { git, commit, mainIs } = repo(t);
  const hotfix = commit("fix: on main");
  mainIs("HEAD");
  git("checkout", "-q", "-b", "pr", "v0.1.0");
  const inner = commit("feat: inner");
  git("checkout", "-q", "-b", "release/0.2", "v0.1.0");
  git("merge", "-q", "--no-ff", "-m", "feat: a (#2)", "pr");
  const merged = git("rev-parse", "HEAD");
  git("merge", "-q", "--no-ff", "-m", "chore: merge main (#3)", hotfix);
  const own = ownCommits(git, "v0.1.0");
  assert.ok(own.has(hotfix) && own.has(merged));
  assert.ok(!own.has(inner));
});

test("next patch", () => assert.equal(nextPatch("0.3.9"), "0.3.10"));
