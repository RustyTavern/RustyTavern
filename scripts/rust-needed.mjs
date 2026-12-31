#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Says whether a pull request changes anything the Rust jobs read. `clippy`, the
// two `test` jobs and `perf` in ci.yml run it and skip their work when the answer
// is no. Pushes do not ask: they always run everything.
//
//   node scripts/rust-needed.mjs      prints run=true or run=false
import { answer, isMain } from "./pr-changes.mjs";

// The places the Rust jobs do not read. A file anywhere else counts as a Rust
// input, so a new folder is tested until someone adds it here.
const OUTSIDE = [
  /^(docs|e2e|web|spikes|android|packaging|scripts|\.github|\.githooks|\.claude)\//,
  /^[^/]+\.md$/,
  /^(Dockerfile|\.dockerignore|docker-compose\.yml|\.nvmrc)$/,
];

// The files in those places that Rust code does read, and what decides here.
// rust-needed.test.mjs fails when Rust code names one that is missing.
const READ = [
  /^web\/dist\//,
  /^docs\/desktop\.md$/,
  /^web\/src\/app\.css$/,
  /^web\/src\/lib\/i18n\/en\/errors\.ts$/,
  /^web\/src\/lib\/api\/types\.gen\.ts$/,
  /^scripts\/(rust-needed|rust-tests|pr-changes)\.mjs$/,
  /^\.github\/workflows\/ci\.yml$/,
];

const any = (list, file) => list.some((one) => one.test(file));

export const rustNeeded = (files) => files.length === 0 || files.some((file) => !any(OUTSIDE, file) || any(READ, file));

if (isMain(import.meta.url)) {
  answer(rustNeeded, {
    yes: "This pull request changes something Rust code reads: running this job.",
    no: "Nothing here is read by Rust code: skipping the work of this job.",
  });
}
