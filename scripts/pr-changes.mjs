// SPDX-License-Identifier: AGPL-3.0-or-later
//
// What a pull request changes, for the scripts that let a job in ci.yml skip its
// work (docker-needed.mjs, rust-needed.mjs).
//
// HEAD has to be the merge commit GitHub makes for a pull request, fetched with
// its parents. Whatever goes wrong here, the answer is to run.
import { execFileSync } from "node:child_process";
import { appendFileSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";

/** The files a pull request changes, from its merge commit. Throws if HEAD is not one. */
export function changedFiles(cwd = process.cwd()) {
  const git = (...args) => execFileSync("git", args, { cwd, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
  git("rev-parse", "--verify", "HEAD^2");
  // Without rename detection a file moved away is listed under its old name too.
  return git("diff", "--no-renames", "--name-only", "-z", "HEAD^1", "HEAD").split("\0").filter(Boolean);
}

/** Whether the module at this URL is the program that was started. */
export const isMain = (url) => Boolean(process.argv[1]) && realpathSync(process.argv[1]) === fileURLToPath(url);

/** Prints run=true or run=false, and hands it to the later steps of the job. */
export function answer(needed, { yes, no }) {
  let run = true;
  try {
    run = needed(changedFiles());
    console.log(run ? yes : no);
  } catch (error) {
    console.log(`::warning::Could not tell what changed, so everything runs: ${String(error.message).split("\n")[0]}`);
  }
  console.log(`run=${run}`);
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `run=${run}\n`);
}
