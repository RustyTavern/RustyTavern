// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Merges main into a release branch and pushes the merge commit as the release
// app. A pull request cannot do it: those are squash merged, and a squash
// leaves the branch without main's commits, so it would still count as behind.
//
//   node scripts/release/merge-main.mjs <checkout> <branch> [pull request]
//
// What git or this script cannot merge safely is resolved in a pull request
// first. Given its number, the script pushes that pull request's own commit.
import { execFileSync } from "node:child_process";
import { appendFileSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { isAncestor } from "./cut-steps.mjs";

const MIGRATIONS = "crates/rt-store/migrations";

/** A reason to stop that is meant for the person who started the run. */
export class Refused extends Error {}

const lines = (text) => text.split("\n").filter(Boolean);

/**
 * Merges `origin/main` into `branch`, which is checked out where `git` runs.
 * Returns the merge commit, or undefined when the branch already has
 * everything on main. Nothing is pushed.
 */
export function mergeMain(git, branch) {
  if (isAncestor(git, "origin/main", "HEAD")) return undefined;
  const byHand =
    `Merge main into a new branch made from ${branch}, open a pull request from it into ${branch}, leave auto-merge off, and when it is green run Cut release in \`merge-main\` mode with its number.`;
  // Both sides may have used the same number, or rebuilt the same table. Git
  // merges either without a conflict.
  const added = (from, to) => lines(git("diff", "--name-only", "--diff-filter=A", `${from}...${to}`, "--", MIGRATIONS));
  if (added("HEAD", "origin/main").length && added("origin/main", "HEAD").length) {
    throw new Refused(`main and ${branch} both added a migration, so someone has to look at them together. ${byHand} \`scripts/sync-main\` does the merge and renumbers.`);
  }
  try {
    git("merge", "-q", "--no-ff", "-m", `chore: merge main into ${branch}`, "origin/main");
  } catch (error) {
    const files = lines(git("diff", "--name-only", "--diff-filter=U"));
    if (!files.length) throw error;
    git("merge", "--abort");
    throw new Refused(`main conflicts with ${branch} in ${files.join(", ")}. ${byHand}`);
  }
  return git("rev-parse", "HEAD");
}

/** Why the commit of a pull request cannot become the tip of `branch`. Its commit has been fetched. */
export function resolvedProblems(git, branch, pr) {
  const name = `#${pr.number}`;
  if (pr.state !== "open") return [`${name} is not open.`];
  if (pr.base.ref !== branch) return [`${name} goes into ${pr.base.ref}, not ${branch}.`];
  // First parents only: the release notes follow them to find what landed on the branch.
  if (!lines(git("rev-list", "--first-parent", pr.head.sha)).includes(git("rev-parse", "HEAD"))) {
    return [`${name} does not continue from the tip of ${branch}. Merge ${branch} into it if the branch moved, or start again from ${branch} if it was made from main.`];
  }
  if (!isAncestor(git, "origin/main", pr.head.sha)) return [`${name} does not have everything on main. Merge main into it.`];
  return [];
}

/** Why a commit is not green: every check has to have passed, and every required one has to be there. */
export function checkProblems(checks, statuses, required) {
  const ran = [
    ...checks.map((check) => ({ id: check.id, name: check.name, result: check.conclusion ?? check.status })),
    ...statuses.map((status) => ({ id: 0, name: status.context, result: status.state })),
  ];
  const passed = ({ result }) => ["success", "skipped", "neutral"].includes(result);
  // A newer CI run cancels the one before it. Any other result counts even if
  // a check with the same name passed: two workflows can share a name.
  const replaced = (check) => check.result === "cancelled" && ran.some((other) => other.name === check.name && other.id > check.id);
  const found = ran.filter((check) => !passed(check) && !replaced(check)).map(({ name, result }) => `${name}: ${result}`);
  for (const name of required) if (!ran.some((check) => check.name === name)) found.push(`${name}: did not run`);
  return found;
}

function main([root, branch, number]) {
  const { env } = process;
  const git = (...args) =>
    execFileSync("git", args, { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], maxBuffer: 64 << 20 }).trim();
  const api = (path) =>
    JSON.parse(execFileSync("gh", ["api", `repos/${env.GITHUB_REPOSITORY}/${path}`], { encoding: "utf8", maxBuffer: 64 << 20 }));
  const summary = (text) => {
    console.log(text);
    if (env.GITHUB_STEP_SUMMARY) appendFileSync(env.GITHUB_STEP_SUMMARY, `${text}\n`);
  };

  if (!/^release\/\d/.test(branch)) throw new Refused(`main is merged into a release/<version> branch, not ${branch}.`);
  let sha;
  if (number) {
    if (!/^\d+$/.test(number)) throw new Refused("Give the pull request's number only.");
    const pr = api(`pulls/${number}`);
    git("fetch", "-q", "origin", `refs/pull/${number}/head`);
    const found = resolvedProblems(git, branch, pr);
    if (!found.length) {
      const { total_count, check_runs } = api(`commits/${pr.head.sha}/check-runs?per_page=100`);
      if (total_count > check_runs.length) throw new Refused(`#${number} has more than 100 checks, which this script cannot read.`);
      const required = api(`rules/branches/${encodeURIComponent(branch)}?per_page=100`)
        .filter((rule) => rule.type === "required_status_checks")
        .flatMap((rule) => rule.parameters.required_status_checks.map((check) => check.context));
      const { statuses } = api(`commits/${pr.head.sha}/status?per_page=100`);
      found.push(...checkProblems(check_runs, statuses, required).map((problem) => `#${number} is not green. ${problem}`));
    }
    if (found.length) throw new Refused(found.join("\n"));
    sha = pr.head.sha;
    // The checkout follows, so a caller goes on from what was pushed.
    git("merge", "-q", "--ff-only", sha);
  } else {
    sha = mergeMain(git, branch);
  }
  if (!sha) return summary(`${branch} already has everything on main.`);

  if (!env.PUSH_URL) throw new Refused("Only the release app can push to a release branch. Set it up as docs/releasing.md says.");
  try {
    // Not forced, so it fails if the branch moved in the meantime.
    git("push", "-q", env.PUSH_URL, `${sha}:refs/heads/${branch}`);
  } catch (error) {
    // Not error.message, which repeats the command and the token in it.
    console.log(error.stderr);
    throw new Refused(
      `GitHub refused the push to ${branch}; its reason is above. If the branch moved, run this again. If a rule blocked it, the release app is missing from the bypass list of the release branch ruleset. If it was about workflow files, see "Release app" in docs/releasing.md.`,
    );
  }
  summary(`Merged main into ${branch}: ${sha}`);
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    if (!(error instanceof Refused)) throw error;
    for (const line of error.message.split("\n")) console.log(`::error::${line}`);
    process.exit(1);
  }
}
