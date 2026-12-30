#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Says which crates the `test` jobs in ci.yml can leave out on a pull request,
// because nothing it changes reaches them. Pushes do not ask: they test all.
//
//   node scripts/rust-tests.mjs      prints exclude=--exclude rt-store ...
import { execFileSync } from "node:child_process";
import { appendFileSync } from "node:fs";
import { changedFiles, isMain } from "./pr-changes.mjs";
import { rustNeeded } from "./rust-needed.mjs";

// The only crates that are ever left out. The others take a few seconds
// together, or depend on nearly everything (rt-server). Leaving out others can
// also change the features Cargo picks for shared dependencies (rt-embed does),
// and then they are rebuilt instead of read from the cache.
export const CAN_SKIP = ["rt-store", "rt-interop", "rt-ext", "rt-engine"];

/** The crates of the workspace and the ones each names in its Cargo.toml, dev-dependencies too. */
export function workspace(cwd = process.cwd()) {
  const text = execFileSync("cargo", ["metadata", "--no-deps", "--format-version", "1"], { cwd, encoding: "utf8", maxBuffer: 1 << 26, stdio: ["ignore", "pipe", "pipe"] });
  const { packages } = JSON.parse(text);
  const names = new Set(packages.map(({ name }) => name));
  return new Map(packages.map(({ name, dependencies }) => [name, dependencies.map((one) => one.name).filter((one) => names.has(one))]));
}

/** A crate and everything it depends on, also through other crates. */
export function reads(crate, crates, seen = new Set()) {
  if (seen.has(crate)) return seen;
  seen.add(crate);
  for (const one of crates.get(crate) ?? []) reads(one, crates, seen);
  return seen;
}

/** The crates whose tests these files cannot change. None when in doubt. */
export function untouched(files, crates) {
  const changed = new Set();
  for (const file of files) {
    if (!rustNeeded([file])) continue;
    const [, crate, rest] = file.match(/^crates\/([^/]+)\/(.+)$/) ?? [];
    // A manifest can change the features another crate is built with.
    if (!crates.has(crate) || rest === "Cargo.toml") return [];
    changed.add(crate);
  }
  if (changed.size === 0) return [];
  return CAN_SKIP.filter((crate) => crates.has(crate) && ![...reads(crate, crates)].some((one) => changed.has(one)));
}

if (isMain(import.meta.url)) {
  let skip = [];
  try {
    skip = untouched(changedFiles(), workspace());
    console.log(skip.length ? `Nothing here reaches ${skip.join(", ")}: leaving out their tests.` : "Testing every crate.");
  } catch (error) {
    console.log(`::warning::Could not tell which crates changed, so all are tested: ${String(error.message).split("\n")[0]}`);
  }
  const line = `exclude=${skip.map((crate) => `--exclude ${crate}`).join(" ")}\n`;
  process.stdout.write(line);
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, line);
}
