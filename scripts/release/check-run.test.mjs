// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { REQUIRED, WORKFLOW, gateProblems, originProblems, prProblems, runProblems } from "./check-run.mjs";

const run = { id: 1, path: WORKFLOW, event: "workflow_dispatch", status: "completed", conclusion: "success" };
// The second step's own jobs are always skipped in the first run.
const jobs = [...REQUIRED.map((name) => ({ name, conclusion: "success" })), { name: "publish", conclusion: "skipped" }];
const but = (name, conclusion) => jobs.map((j) => (j.name === name ? { name, conclusion } : j));

test("a run where every job passed can be published", () => assert.deepEqual(runProblems(run, jobs), []));

test("a skipped, cancelled, failed or missing job stops it, whatever the run says", () => {
  const mac = "build / test (macos-latest)";
  for (const conclusion of ["skipped", "cancelled", "failure", null]) {
    assert.deepEqual(runProblems(run, but(mac, conclusion)), [`${mac}: ${conclusion}`]);
  }
  assert.deepEqual(runProblems(run, jobs.filter((j) => j.name !== mac)), [`${mac}: did not run`]);
});

test("a build job this list does not know yet still counts", () => {
  assert.deepEqual(runProblems(run, [...jobs, { name: "build / new", conclusion: "failure" }]), ["build / new: failure"]);
});

test("only a finished Cut release run counts", () => {
  assert.match(runProblems({ ...run, path: ".github/workflows/ci.yml" }, jobs)[0], /not a Cut release run/);
  assert.match(runProblems({ ...run, status: "in_progress" }, jobs)[0], /has not finished/);
});

test("a release run counts only from main's own copy of the workflow", () => {
  const from = (head_branch) => ({ ...run, head_branch, head_sha: "abc" });
  assert.deepEqual(originProblems(from("main"), "ahead"), []);
  assert.deepEqual(originProblems(from("main"), "identical"), []);
  for (const status of ["behind", "diverged", undefined]) {
    assert.match(originProblems(from("main"), status)[0], /abc, which is not on main/);
  }
  // A merged branch's commits are on main too.
  assert.match(originProblems(from("claude/other"), "ahead")[0], /started from claude\/other, not main/);
});

test("publishing a release checks where the first run came from", () => {
  const text = readFileSync(new URL("../../.github/workflows/semantic-release.yml", import.meta.url), "utf8");
  const step = text.split(/^      - /m).filter((s) => s.includes("check-run.mjs origin"));
  assert.equal(step.length, 1);
  assert.match(step[0], /^        if: steps\.info\.outputs\.mode == 'release'$/m);
  assert.match(step[0], /check-run\.mjs origin "\$RUN_ID"/);
});

test("the pull request must still be at the tested commit", () => {
  const pr = { number: 5, state: "open", merged_at: null, head: { sha: "a" } };
  assert.deepEqual(prProblems(pr, "v1.0.0", "a"), []);
  assert.match(prProblems(pr, "v1.0.0", "b")[0], /#5 is at a, but b was built/);
  assert.match(prProblems(undefined, "v1.0.0", "a")[0], /no pull request/);
  assert.match(prProblems({ ...pr, state: "closed" }, "v1.0.0", "a")[0], /closed without merging/);
  // Publishing again after it merged and a later job failed.
  assert.deepEqual(prProblems({ ...pr, state: "closed", merged_at: "now" }, "v1.0.0", "a"), []);
});

test("publishing needs an environment that someone has to approve", () => {
  const rule = { type: "required_reviewers", reviewers: [{ type: "User", reviewer: { login: "owner" } }] };
  assert.deepEqual(gateProblems({ protection_rules: [{ type: "branch_policy" }, rule] }), []);
  for (const env of [undefined, {}, { protection_rules: [{ type: "branch_policy" }] }, { protection_rules: [{ ...rule, reviewers: [] }] }]) {
    assert.match(gateProblems(env)[0], /no required reviewer/);
  }
});

test("merging and publishing wait for the approval", () => {
  const text = readFileSync(new URL("../../.github/workflows/semantic-release.yml", import.meta.url), "utf8");
  const job = (name) => text.split(new RegExp(`^  ${name}:$`, "m"))[1].split(/^  \w+:$/m)[0];
  assert.match(job("approve"), /^    environment: release$/m);
  assert.match(job("merge"), /^    needs: \[verify, approve\]$/m);
  assert.match(job("publish"), /^    needs: \[verify, merge\]$/m);
  assert.match(job("dockerhub"), /^    needs: \[verify, publish\]$/m);
  // A status function in `if` would run the job without the approval.
  for (const name of ["merge", "publish", "dockerhub"]) assert.doesNotMatch(job(name), /^    if:.*(always|cancelled|failure)\(/m);
});

test("the list names every platform release.yml builds", () => {
  const text = readFileSync(new URL("../../.github/workflows/release.yml", import.meta.url), "utf8");
  const rows = [...text.matchAll(/^ +- \{ os: ([^,]+), (.*) \}$/gm)].map(([, os, rest]) => {
    const values = rest.split(", ").map((pair) => pair.split(": ")[1]);
    return `build / ${rest.startsWith("target") ? "build" : "docker"} (${[os, ...values].join(", ")})`;
  });
  const systems = text.match(/^ +os: \[(.*)\]$/m)[1].split(", ").map((os) => `build / test (${os})`);
  assert.deepEqual([...systems, ...rows, "build / e2e"].sort(), REQUIRED.filter((n) => n.startsWith("build")).sort());
});
