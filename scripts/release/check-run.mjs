// SPDX-License-Identifier: AGPL-3.0-or-later
//
// First job of Cut release in `publish` mode: is the run it was given fit to
// publish? A run's own green tick is not enough, because GitHub counts a
// skipped job as passed.
//
//   node scripts/release/check-run.mjs gate                the approval it will wait for
//   node scripts/release/check-run.mjs jobs <run id>       the run and its jobs
//   node scripts/release/check-run.mjs origin <run id>     the branch and commit it ran from
//   node scripts/release/check-run.mjs pr <tag> <sha>      its pull request
import { execFileSync } from "node:child_process";
import { appendFileSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";

export const WORKFLOW = ".github/workflows/semantic-release.yml";

/** Every job that has to have run, by the name GitHub gives it. */
export const REQUIRED = [
  "cut",
  "build / test (ubuntu-latest)",
  "build / test (windows-latest)",
  "build / test (macos-latest)",
  "build / build (windows-latest, x86_64-pc-windows-msvc)",
  "build / build (macos-latest, aarch64-apple-darwin)",
  "build / build (macos-15-intel, x86_64-apple-darwin)",
  "build / build (ubuntu-22.04, x86_64-unknown-linux-gnu)",
  "build / build (ubuntu-22.04-arm, aarch64-unknown-linux-gnu)",
  "build / e2e",
  "build / docker (ubuntu-latest, linux/amd64, amd64)",
  "build / docker (ubuntu-22.04-arm, linux/arm64, arm64)",
  "ready",
];

/** Why the run cannot be published. An empty list means it can. */
export function runProblems(run, jobs) {
  if (run.path?.split("@")[0] !== WORKFLOW || run.event !== "workflow_dispatch") {
    return [`Run ${run.id} is not a Cut release run.`];
  }
  if (run.status !== "completed") return [`Run ${run.id} has not finished.`];
  const found = [];
  for (const name of REQUIRED) {
    const job = jobs.find((j) => j.name === name);
    if (!job) found.push(`${name}: did not run`);
    else if (job.conclusion !== "success") found.push(`${name}: ${job.conclusion}`);
  }
  // Anything else in the build counts too, such as a platform added later.
  for (const job of jobs) {
    if (job.name.startsWith("build") && !REQUIRED.includes(job.name) && job.conclusion !== "success") {
      found.push(`${job.name}: ${job.conclusion}`);
    }
  }
  return found;
}

/**
 * Why a run's word cannot be trusted for a real release: another branch can
 * hold a changed copy of the workflow that tests less. `compared` is GitHub's
 * status for main against the run's commit.
 *
 * Both are needed. A merged branch leaves its commits in main's history, so the
 * commit alone does not tell; and a tag can also be called `main`.
 */
export function originProblems(run, compared) {
  if (run.head_branch !== "main") {
    return [`Run ${run.id} was started from ${run.head_branch}, not main. Run Cut release again on main.`];
  }
  if (compared !== "ahead" && compared !== "identical") {
    return [`Run ${run.id} used the workflow at ${run.head_sha}, which is not on main. Run Cut release again on main.`];
  }
  return [];
}

/** Why the `approve` job would not stop for anyone. `env` is undefined when there is no such environment. */
export function gateProblems(env) {
  const rule = env?.protection_rules?.find((r) => r.type === "required_reviewers");
  if (rule?.reviewers?.length) return [];
  return ["The GitHub environment `release` has no required reviewer, so nothing would wait for approval. Set it up as docs/releasing.md says."];
}

/** Why the release pull request cannot be merged as what was tested. */
export function prProblems(pr, tag, sha) {
  if (!pr) return [`There is no pull request from release/${tag} to main.`];
  if (pr.head.sha !== sha) return [`#${pr.number} is at ${pr.head.sha}, but ${sha} was built and tested. Run Cut release again.`];
  if (pr.state === "closed" && !pr.merged_at) return [`#${pr.number} was closed without merging.`];
  return [];
}

function main([command, ...args]) {
  const repo = process.env.GITHUB_REPOSITORY;
  const api = (path) => JSON.parse(execFileSync("gh", ["api", `repos/${repo}/${path}`], { encoding: "utf8", maxBuffer: 64 << 20 }));
  let found;
  if (command === "gate") {
    // The list, because asking for a missing environment by name is an error.
    found = gateProblems(api("environments?per_page=100").environments.find((e) => e.name === "release"));
  } else if (command === "jobs") {
    const [id] = args;
    if (!/^\d+$/.test(id ?? "")) found = ["Give the ID of the Cut release run to publish: the number in its address."];
    else found = runProblems(api(`actions/runs/${id}`), api(`actions/runs/${id}/jobs?filter=latest&per_page=100`).jobs);
  } else if (command === "origin") {
    const run = api(`actions/runs/${args[0]}`);
    found = originProblems(run, api(`compare/${run.head_sha}...main?per_page=1`).status);
  } else if (command === "pr") {
    const [tag, sha] = args;
    const owner = repo.split("/")[0];
    // Newest first: an earlier cut of the same version left a closed one behind.
    const [pr] = api(`pulls?state=all&base=main&head=${owner}:release/${tag}&sort=created&direction=desc`);
    found = prProblems(pr, tag, sha);
    if (!found.length && process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `pr=${pr.html_url}\n`);
  } else {
    found = ["usage: check-run.mjs gate | jobs <run id> | origin <run id> | pr <tag> <sha>"];
  }
  for (const problem of found) console.log(`::error::${problem}`);
  if (found.length) process.exit(1);
  console.log("ok");
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) main(process.argv.slice(2));
