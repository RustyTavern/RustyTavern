// SPDX-License-Identifier: AGPL-3.0-or-later
//
// What this project's own part of a release must keep doing. The shared part is
// tested in https://github.com/AbyssinianSystems/release-workflows.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";

/** The jobs of a workflow as text, by name. */
const jobs = (name) => {
  const text = readFileSync(new URL(`../.github/workflows/${name}`, import.meta.url), "utf8");
  const parts = text.split(/^jobs:$/m)[1].split(/^  ([\w-]+):$/m);
  return Object.fromEntries(parts.slice(1).flatMap((part, i, all) => (i % 2 ? [] : [[part, all[i + 1]]])));
};
const needs = (job) => (job.match(/^    needs: \[?([^\]\n]*)\]?$/m)?.[1] ?? "").split(", ").filter(Boolean);
const all = jobs("semantic-release.yml");
/** The jobs that change something people see, after the approval inside `finish`. */
const after = ["image", "dockerhub"];

test("CI, releases and the image use the one Rust version in rust-toolchain.toml", () => {
  const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
  const pinned = read("rust-toolchain.toml").match(/^channel = "(\d+\.\d+\.\d+)"$/m)?.[1];
  assert.ok(pinned, "rust-toolchain.toml has to name an exact version");
  assert.deepEqual([...read("Dockerfile").matchAll(/^FROM rust:(\S+)/gm)].map((m) => m[1]), [`${pinned}-alpine`]);
  // Any of these would choose a version of its own.
  for (const name of readdirSync(new URL("../.github/workflows/", import.meta.url))) {
    assert.doesNotMatch(read(`.github/workflows/${name}`), /rust-toolchain@|rustup (default|override|update)|RUSTUP_TOOLCHAIN|cargo \+/, name);
  }
});

test("the approval waits for every job before it", () => {
  const before = Object.keys(all).filter((name) => name !== "finish" && !after.includes(name));
  assert.deepEqual(needs(all.finish).sort(), before.sort());
});

test("image tags move only in a release, after the approval", () => {
  assert.deepEqual(needs(all.image), ["start", "finish"]);
  assert.deepEqual(needs(all.dockerhub), ["start", "image"]);
  // Nothing else in `if`: a status function would run the job without the approval.
  for (const name of after) assert.match(all[name], /^    if: inputs\.mode == 'release'$/m, name);
  for (const [name, job] of Object.entries(all)) if (name !== "image") assert.doesNotMatch(job, /imagetools create/, name);
  assert.match(all.image, /triggering_actor[^]*== Rihoj[^]*imagetools create/);
});

test("macOS is built last", () => {
  const mac = Object.keys(all).filter((name) => /macos-/.test(all[name]));
  assert.deepEqual(mac, ["build-mac"]);
  assert.deepEqual(needs(all["build-mac"]).sort(), ["build", "docker", "e2e", "start"]);
});

test("a release has an archive from every system it builds on", () => {
  const { files } = JSON.parse(readFileSync(new URL("../.github/release.json", import.meta.url), "utf8"));
  const systems = [all.build, all["build-mac"]].flatMap((job) => JSON.parse(job.match(/systems: '(.*)'/)[1]));
  assert.equal(files.length, systems.length);
});
