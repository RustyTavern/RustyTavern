// SPDX-License-Identifier: AGPL-3.0-or-later
//
// What this project's own part of a release must keep doing. The shared part is
// tested in https://github.com/AbyssinianSystems/release-workflows.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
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

test("Windows and Linux build every part that the archive is packed from", () => {
  const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
  assert.match(all.build, /\/build-parts\.yml@/);
  const parts = JSON.parse(all.build.match(/parts: '(.*)'/)[1]);
  const built = [...read("build-part.sh").matchAll(/^  (\w+)\)$/gm)].map((m) => m[1]);
  const packed = [...read("package.sh").matchAll(/"\$PARTS\/(\w+)\//g)].map((m) => m[1]);
  assert.deepEqual(parts, built);
  assert.deepEqual([...new Set(packed)].sort(), [...parts].sort());
  // Alone, as on macOS, package.sh builds them itself.
  assert.ok(read("package.sh").includes(`for part in ${parts.join(" ")}; do`));
});

const { analyze } = jobs("codeql.yml");

test("CodeQL scans Rust at night and on release branches, not on pull requests or main", () => {
  // The expression happens to be JavaScript too.
  const expression = analyze.match(/language: >-\n\s+\$\{\{([^]*?)\}\}/)[1];
  const languages = (event_name, ref, event = {}) =>
    new Function("github", "fromJSON", "startsWith", `return ${expression.trim()}`)({ event_name, ref, event }, JSON.parse, (text, start) => text.startsWith(start));
  const [main, cheap] = ["refs/heads/main", ["actions", "javascript-typescript"]];
  assert.deepEqual(languages("pull_request", "refs/pull/1/merge"), cheap);
  assert.deepEqual(languages("push", main), cheap);
  assert.deepEqual(languages("push", "refs/heads/release/0.6"), ["rust"]);
  assert.deepEqual(languages("workflow_dispatch", main), [...cheap, "rust"]);
  const triggers = readFileSync(new URL("../.github/workflows/codeql.yml", import.meta.url), "utf8").match(/^on:\n([^]*?)^\S/m)[1];
  assert.match(triggers, /^  push:\n    branches: \[main, "release\/\[0-9\]\*"\]$/m);
  assert.match(triggers, /^  pull_request:$/m);
  assert.match(triggers, /^  workflow_dispatch:$/m);
  const crons = [...triggers.matchAll(/- cron: "(.*)"/g)].map((m) => m[1]);
  assert.deepEqual(crons.map((schedule) => languages("schedule", main, { schedule })), [["rust"], [...cheap, "rust"]]);
  // The step that skips a night has to know the nightly one by the same text.
  assert.ok(analyze.includes(`if: github.event.schedule == '${crons[0]}'`));
});

test("a night is skipped only when the last good one scanned the same commit", () => {
  const script = analyze.match(/id: changed[^]*?run: \|\n([^]*?)(?=^ {6}\S)/m)[1].replace(/^ {10}/gm, "");
  const run = (gh) => {
    const dir = mkdtempSync(join(tmpdir(), "codeql-"));
    writeFileSync(join(dir, "gh"), `#!/bin/sh\n${gh}\n`, { mode: 0o755 });
    execFileSync("bash", ["-eo", "pipefail", "-c", script], {
      env: { ...process.env, PATH: `${dir}:${process.env.PATH}`, GITHUB_REPOSITORY: "a/b", GITHUB_SHA: "abc", GITHUB_OUTPUT: join(dir, "out") },
    });
    return readFileSync(join(dir, "out"), "utf8").trim();
  };
  assert.equal(run("echo abc"), "run=false");
  assert.equal(run("echo def"), "run=true");
  assert.equal(run("true"), "run=true", "no good night yet");
  assert.equal(run("echo abc; exit 1"), "run=true", "GitHub did not answer");
  // Every other step waits for the answer.
  const steps = analyze.split(/^ {6}- /m).slice(2);
  assert.equal(steps.length, 3);
  for (const step of steps) assert.match(step, /^ {8}if: steps\.changed\.outputs\.run != 'false'$/m);
});

test("the image's last stage is the Chainguard static base, pinned by digest and kept current", () => {
  const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
  const froms = [...read("Dockerfile").matchAll(/^FROM (\S+)/gm)].map((m) => m[1]);
  assert.match(froms.at(-1), /^cgr\.dev\/chainguard\/static@sha256:[0-9a-f]{64}$/);
  // The data folder has to stay owned by the user earlier images ran as.
  assert.match(read("Dockerfile"), /--chown=65532:65532 \/data/);
  // A pinned digest only stays current when something proposes the next one.
  assert.match(read(".github/dependabot.yml"), /package-ecosystem: docker\n/);
  assert.doesNotMatch(read("docs/docker.md"), /distroless/i);
});
