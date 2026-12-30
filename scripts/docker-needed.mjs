#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Says whether a pull request can break the server image in a way the other
// checks do not see. The `docker` job in ci.yml runs it and skips the build
// when the answer is no. Pushes do not ask: they always build.
//
//   node scripts/docker-needed.mjs      prints run=true or run=false
import { answer, isMain } from "./pr-changes.mjs";

// Not taken from the COPY lines in the Dockerfile: `COPY . .` takes in nearly
// the whole repository. Rust and web sources are left out on purpose: clippy and
// the tests compile the Rust code, web and e2e build the web client, and e2e the
// headless server. Those last two are not required checks, so read them.
const INPUTS = [
  /^Dockerfile$/,
  /^\.dockerignore$/,
  /^scripts\/(smoke-image|(docker-needed|pr-changes)\.mjs)$/,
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

if (isMain(import.meta.url)) {
  answer(dockerNeeded, {
    yes: "This pull request can change the image: building it.",
    no: "Nothing here can break the image alone: skipping the build.",
  });
}
