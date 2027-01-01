// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { test } from "node:test";
import { summarize, table } from "./coverage-summary.mjs";

const file = (filename, count, covered) => ({ filename, summary: { lines: { count, covered } } });
const exp = (...files) => ({ type: "llvm.coverage.json.export", data: [{ files }] });
const root = "/work/repo";

test("lines add up per crate and the percentage is covered over total", () => {
  const rows = summarize(exp(file(`${root}/crates/rt-core/src/a.rs`, 10, 8), file(`${root}/crates/rt-core/src/b.rs`, 10, 2), file(`${root}/crates/rt-store/src/c.rs`, 4, 4)), root);
  assert.deepEqual(rows.crates, [
    { name: "rt-core", count: 20, covered: 10 },
    { name: "rt-store", count: 4, covered: 4 },
  ]);
  assert.deepEqual(rows.total, { name: "total", count: 24, covered: 14 });
});

test("a file outside crates/ is grouped under its first folder", () => {
  const rows = summarize(exp(file(`${root}/sdk/rust/src/lib.rs`, 5, 5)), root);
  assert.deepEqual(rows.crates, [{ name: "sdk", count: 5, covered: 5 }]);
});

test("a crate with no lines reads no lines and does not divide by zero", () => {
  const text = table(summarize(exp(file(`${root}/crates/rt-ext/src/a.rs`, 0, 0)), root));
  assert.match(text, /rt-ext \| 0 \| 0 \| no lines/);
});

test("an empty export has only the total row", () => {
  const rows = summarize(exp(), root);
  assert.deepEqual(rows.crates, []);
  assert.match(table(rows), /total \| 0 \| 0 \| no lines/);
});

test("input that is not an llvm-cov export fails with a message", () => {
  const run = spawnSync("node", ["scripts/coverage-summary.mjs"], { input: '{"hello":1}', encoding: "utf8" });
  assert.notEqual(run.status, 0);
  assert.match(run.stderr, /not an llvm-cov/);
});

test("a known crate missing from the export is listed as no lines", () => {
  const rows = summarize(exp(file(`${root}/crates/rt-core/src/a.rs`, 2, 1)), root, ["rt-core", "rt-store"]);
  assert.deepEqual(rows.crates, [
    { name: "rt-core", count: 2, covered: 1 },
    { name: "rt-store", count: 0, covered: 0 },
  ]);
  assert.match(table(rows), /rt-store \| 0 \| 0 \| no lines/);
});
