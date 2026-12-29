// SPDX-License-Identifier: AGPL-3.0-or-later
//
// For the tests of docker-needed.mjs, rust-needed.mjs and rust-tests.mjs: a
// scratch repository with a pull request in it.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

/** Runs a script of this folder on a pull request's merge commit, or on a plain commit. */
export function answerOf(script, change, { merge = true, base = {} } = {}) {
  const dir = mkdtempSync(join(tmpdir(), "pr-changes-"));
  try {
    const git = (...args) => execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", ...args], { cwd: dir, stdio: "pipe" });
    const write = (path, text) => {
      mkdirSync(dirname(join(dir, path)), { recursive: true });
      writeFileSync(join(dir, path), text);
    };
    const commit = (text) => (git("add", "-A"), git("commit", "-qm", text));
    git("init", "-q", "-b", "main");
    write("Dockerfile", "FROM scratch\n");
    write("e2e/a.ts", "a\n");
    for (const [path, text] of Object.entries(base)) write(path, text);
    commit("base");
    git("checkout", "-qb", "work");
    change({ git, write });
    commit("work");
    if (merge) {
      // What went into the base since then is not part of the pull request.
      git("checkout", "-q", "main");
      write("Cargo.lock", "new\n");
      commit("other");
      git("merge", "-q", "--no-ff", "-m", "merge", "work");
    }
    const output = join(dir, ".git", "output");
    writeFileSync(output, "");
    const run = spawnSync(process.execPath, [fileURLToPath(new URL(script, import.meta.url))], { cwd: dir, encoding: "utf8", env: { ...process.env, GITHUB_OUTPUT: output } });
    assert.equal(run.status, 0, run.stderr);
    return { output: readFileSync(output, "utf8"), log: run.stdout };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
