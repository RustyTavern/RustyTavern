#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Says whether a pull request can break the server image in a way the other
// checks do not see. The `docker` job in ci.yml runs it and skips the build
// when the answer is no. Pushes do not ask: they always build.
//
//   node scripts/docker-needed.mjs      prints run=true or run=false
//
// HEAD has to be the merge commit GitHub makes for a pull request, fetched with
// its parents. Whatever goes wrong here, the answer is to build.
import { execFileSync } from "node:child_process";
import { appendFileSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";

// Not taken from the COPY lines in the Dockerfile: `COPY . .` takes in nearly
// the whole repository. Rust and web sources are left out on purpose: clippy and
// the tests compile the Rust code, web and e2e build the web client, and e2e the
// headless server. Those last two are not required checks, so read them.
const INPUTS = [
  /^Dockerfile$/,
  /^\.dockerignore$/,
  /^scripts\/(smoke-image|docker-needed\.mjs)$/,
  /^\.github\/workflows\/ci\.yml$/,
  /^rust-toolchain\.toml$/,
  /^\.cargo\//,
  /^Cargo\.(toml|lock)$/,
  // The Servo window has its own lockfile and .dockerignore leaves it out.
  /^crates\/(?!rt-servo-host\/)[^/]+\/(Cargo\.toml|build\.rs)$/,
  // It names the RUSTYTAVERN_* variables the Dockerfile sets. Only the image's
  // smoke test uses them.
  /^crates\/rt-server\/src\/main\.rs$/,
  // Manifests and build config. The web stage has only web/ and sdk/ui/.
  /^web\/[^/]+$/,
  /^sdk\/ui\//,
];

export const dockerNeeded = (files) => files.length === 0 || files.some((file) => INPUTS.some((input) => input.test(file)));

/** The files a pull request changes, from its merge commit. Throws if HEAD is not one. */
export function changedFiles(cwd = process.cwd()) {
  const git = (...args) => execFileSync("git", args, { cwd, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
  git("rev-parse", "--verify", "HEAD^2");
  // Without rename detection a file moved away is listed under its old name too.
  return git("diff", "--no-renames", "--name-only", "-z", "HEAD^1", "HEAD").split("\0").filter(Boolean);
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  let run = true;
  try {
    run = dockerNeeded(changedFiles());
    console.log(run ? "This pull request can change the image: building it." : "Nothing here can break the image alone: skipping the build.");
  } catch (error) {
    console.log(`::warning::Could not tell what changed, so the image is built: ${String(error.message).split("\n")[0]}`);
  }
  console.log(`run=${run}`);
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `run=${run}\n`);
}
