// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { checkProblems } from "./merge-main.mjs";

const SCRIPT = fileURLToPath(new URL("./merge-main.mjs", import.meta.url));
const BRANCH = "release/0.5";
const MIGRATIONS = "crates/rt-store/migrations";

/** A remote with main and release/0.5 at the same commit, and a clone on release/0.5. */
function repo(t) {
  const dir = mkdtempSync(join(tmpdir(), "rt-merge-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  // A git hook runs this suite with GIT_DIR set to the real repository.
  const env = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^(GIT_|GITHUB_)/.test(k)));
  for (const who of ["AUTHOR", "COMMITTER"]) Object.assign(env, { [`GIT_${who}_NAME`]: "t", [`GIT_${who}_EMAIL`]: "t@example.com" });
  Object.assign(env, { GIT_CONFIG_COUNT: "1", GIT_CONFIG_KEY_0: "commit.gpgsign", GIT_CONFIG_VALUE_0: "false" });
  const [remote, root, bin] = ["remote", "work", "bin"].map((name) => join(dir, name));
  mkdirSync(bin);
  execFileSync("git", ["init", "-q", "--bare", "-b", "main", remote], { env });
  execFileSync("git", ["init", "-q", "-b", "main", root], { env });
  const git = (...args) => execFileSync("git", args, { cwd: root, env, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }).trim();
  const commit = (message, files = {}) => {
    for (const [path, text] of Object.entries(files)) {
      mkdirSync(dirname(join(root, path)), { recursive: true });
      writeFileSync(join(root, path), text);
    }
    git("add", ".");
    git("commit", "-q", "--allow-empty", "-m", message);
    return git("rev-parse", "HEAD");
  };
  /** Commits on `branch` and pushes it, then goes back to the release branch. */
  const land = (branch, message, files) => {
    git("checkout", "-q", branch);
    const sha = commit(message, files);
    git("push", "-q", "origin", branch);
    git("checkout", "-q", BRANCH);
    return sha;
  };
  git("remote", "add", "origin", remote);
  commit("chore: start", { "a.txt": "a\n", [`${MIGRATIONS}/0001_a.sql`]: "" });
  git("branch", BRANCH);
  git("push", "-q", "origin", "main", BRANCH);
  git("checkout", "-q", BRANCH);

  const tip = () => git("ls-remote", "origin", `refs/heads/${BRANCH}`).split("\t")[0];
  const run = (args = [], extra = {}) => {
    const { status, stdout, stderr } = spawnSync(process.execPath, [SCRIPT, root, BRANCH, ...args], {
      env: { ...env, PUSH_URL: remote, GITHUB_REPOSITORY: "o/r", ...extra },
      encoding: "utf8",
    });
    return { status, out: stdout + stderr };
  };
  /** Runs it for pull request 7, whose head is `sha`, with a stand-in for `gh`. */
  const runPr = (sha, { checks = [{ id: 1, name: "fmt", conclusion: "success" }], base = BRANCH } = {}) => {
    git("push", "-q", "origin", `+${sha}:refs/pull/7/head`);
    const answers = {
      "repos/o/r/pulls/7": { number: 7, state: "open", base: { ref: base }, head: { sha } },
      [`repos/o/r/commits/${sha}/check-runs?per_page=100`]: { total_count: checks.length, check_runs: checks },
      [`repos/o/r/commits/${sha}/status?per_page=100`]: { statuses: [] },
      "repos/o/r/rules/branches/release%2F0.5?per_page=100": [
        { type: "required_status_checks", parameters: { required_status_checks: [{ context: "fmt" }] } },
      ],
    };
    writeFileSync(join(bin, "answers.json"), JSON.stringify(answers));
    writeFileSync(
      join(bin, "gh"),
      `#!/usr/bin/env node\nconst a = require("./answers.json")[process.argv[3]];\nif (!a) process.exit(1);\nconsole.log(JSON.stringify(a));\n`,
      { mode: 0o755 },
    );
    return run(["7"], { PATH: `${bin}${delimiter}${process.env.PATH}` });
  };
  return { git, commit, land, tip, run, runPr };
}

const skip = process.platform === "win32" && "the stand-in for gh is a script";

test("main is merged with a merge commit on top of the branch", (t) => {
  const r = repo(t);
  const feature = r.land(BRANCH, "feat: b", { "b.txt": "b\n" });
  const fix = r.land("main", "ci: fix", { "c.txt": "c\n" });
  const { status, out } = r.run();
  assert.equal(status, 0, out);
  assert.equal(r.git("show", "-s", "--format=%P %s", r.tip()), `${feature} ${fix} chore: merge main into ${BRANCH}`);
});

test("a branch with nothing of its own still gets a merge commit", (t) => {
  const r = repo(t);
  const before = r.tip();
  const fix = r.land("main", "ci: fix");
  assert.equal(r.run().status, 0);
  assert.equal(r.git("show", "-s", "--format=%P", r.tip()), `${before} ${fix}`);
});

test("a branch that has everything on main is left alone, app or not", (t) => {
  const r = repo(t);
  const before = r.land(BRANCH, "feat: b");
  const { status, out } = r.run([], { PUSH_URL: "" });
  assert.equal(status, 0, out);
  assert.match(out, /already has everything/);
  assert.equal(r.tip(), before);
});

test("a conflict is named, undone and not pushed", (t) => {
  const r = repo(t);
  const before = r.land(BRANCH, "feat: b", { "a.txt": "ours\n" });
  r.land("main", "ci: fix", { "a.txt": "theirs\n" });
  const { status, out } = r.run();
  assert.equal(status, 1);
  assert.match(out, /::error::main conflicts with release\/0\.5 in a\.txt\./);
  assert.equal(r.tip(), before);
  assert.equal(r.git("status", "--porcelain"), "");
});

test("migrations on both sides are refused, on one side merged", (t) => {
  const r = repo(t);
  r.land("main", "fix: x", { [`${MIGRATIONS}/0002_main.sql`]: "" });
  assert.equal(r.run().status, 0);
  const before = r.land(BRANCH, "feat: y", { [`${MIGRATIONS}/0003_ours.sql`]: "" });
  r.land("main", "fix: z", { [`${MIGRATIONS}/0003_main.sql`]: "" });
  const { status, out } = r.run();
  assert.equal(status, 1);
  assert.match(out, /both added a migration/);
  assert.equal(r.tip(), before);
});

test("a branch that moved meanwhile is not overwritten", (t) => {
  const r = repo(t);
  r.land("main", "ci: fix");
  const old = r.tip();
  const moved = r.land(BRANCH, "feat: b");
  r.git("reset", "-q", "--hard", old);
  const { status, out } = r.run();
  assert.equal(status, 1);
  assert.match(out, /refused the push/);
  assert.equal(r.tip(), moved);
});

test("without the app nothing is pushed, and only release branches are accepted", (t) => {
  const r = repo(t);
  const before = r.tip();
  r.land("main", "ci: fix");
  assert.match(r.run([], { PUSH_URL: "" }).out, /Only the release app can push/);
  const { status } = spawnSync(process.execPath, [SCRIPT, ".", "main"], { encoding: "utf8" });
  assert.equal(status, 1);
  assert.equal(r.tip(), before);
});

/** A release branch and main that conflict, and a pull request branch that resolved it. */
function resolved(t) {
  const r = repo(t);
  r.land(BRANCH, "feat: b", { "a.txt": "ours\n" });
  r.land("main", "ci: fix", { "a.txt": "theirs\n" });
  r.git("checkout", "-q", "-b", "fix/merge-main");
  try {
    r.git("merge", "-q", "main");
  } catch {}
  const sha = r.commit("chore: merge main", { "a.txt": "both\n" });
  r.git("checkout", "-q", BRANCH);
  return { ...r, sha };
}

test("a green pull request that resolved the conflict is pushed as it is", { skip }, (t) => {
  const r = resolved(t);
  const { status, out } = r.runPr(r.sha);
  assert.equal(status, 0, out);
  assert.equal(r.tip(), r.sha);
});

test("a pull request is refused when red, behind, for another branch or made from main", { skip }, (t) => {
  const r = resolved(t);
  const before = r.tip();
  const refused = (pattern, ...args) => {
    const { status, out } = r.runPr(...args);
    assert.equal(status, 1, out);
    assert.match(out, pattern);
    assert.equal(r.tip(), before);
  };
  refused(/#7 is not green\. fmt: failure/, r.sha, { checks: [{ id: 1, name: "fmt", conclusion: "failure" }] });
  refused(/fmt: did not run/, r.sha, { checks: [] });
  refused(/goes into main/, r.sha, { base: "main" });
  refused(/does not have everything on main/, before);

  r.git("checkout", "-q", "--detach", "main");
  r.git("merge", "-q", "-s", "ours", "-m", "chore: wrong way round", before);
  const reversed = r.git("rev-parse", "HEAD");
  r.git("checkout", "-q", BRANCH);
  refused(/does not continue from the tip/, reversed);
});

test("a pull request made before the branch moved is refused", { skip }, (t) => {
  const r = resolved(t);
  const moved = r.land(BRANCH, "feat: later");
  const { status, out } = r.runPr(r.sha);
  assert.equal(status, 1);
  assert.match(out, /does not continue from the tip/);
  assert.equal(r.tip(), moved);
});

test("a cancelled check that ran again is fine, a red or running one is not", () => {
  const checks = [
    { id: 2, name: "fmt", conclusion: "success" },
    { id: 1, name: "fmt", conclusion: "cancelled" },
    { id: 3, name: "macos", conclusion: "skipped" },
  ];
  assert.deepEqual(checkProblems(checks, [], ["fmt", "macos"]), []);
  assert.deepEqual(checkProblems([{ id: 1, name: "CodeQL", conclusion: "failure" }, { id: 2, name: "CodeQL", conclusion: "success" }], [], []), ["CodeQL: failure"]);
  assert.deepEqual(checkProblems([{ id: 1, name: "e2e", conclusion: null, status: "in_progress" }], [], []), ["e2e: in_progress"]);
  assert.deepEqual(checkProblems([], [{ context: "ext", state: "pending" }], []), ["ext: pending"]);
});
