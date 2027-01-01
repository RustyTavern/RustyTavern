#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Turns `cargo llvm-cov --json` output into a Markdown table of line coverage per
// crate, for the run summary of coverage.yml. Report only: it never fails on a
// low number.
//
//   node scripts/coverage-summary.mjs [repo-root] < coverage.json
import { readdirSync, readFileSync } from "node:fs";
import { relative } from "node:path";
import { pathToFileURL } from "node:url";

// A crate is the folder under crates/; anything else (sdk/, extensions/) is
// grouped under its first folder.
const groupOf = (path) => {
  const parts = path.split("/").filter(Boolean);
  return parts[0] === "crates" && parts[1] ? parts[1] : parts[0] ?? "other";
};

// `known` are crates that must get a row even when the export has none of their files.
export const summarize = (report, root, known = []) => {
  if (report?.type !== "llvm.coverage.json.export" || !Array.isArray(report.data)) throw new Error("not an llvm-cov JSON export");
  const groups = new Map();
  for (const { files } of report.data) {
    for (const { filename, summary } of files) {
      const name = groupOf(filename.startsWith(root) ? relative(root, filename).split("\\").join("/") : filename);
      const one = groups.get(name) ?? { name, count: 0, covered: 0 };
      one.count += summary.lines.count;
      one.covered += summary.lines.covered;
      groups.set(name, one);
    }
  }
  for (const name of known) if (!groups.has(name)) groups.set(name, { name, count: 0, covered: 0 });
  const crates = [...groups.values()].sort((a, b) => a.name.localeCompare(b.name));
  const total = { name: "total", count: crates.reduce((n, c) => n + c.count, 0), covered: crates.reduce((n, c) => n + c.covered, 0) };
  return { crates, total };
};

const percent = ({ count, covered }) => (count === 0 ? "no lines" : `${((covered / count) * 100).toFixed(1)}%`);

export const table = ({ crates, total }) =>
  ["| Crate | Lines | Covered | Coverage |", "|---|---|---|---|", ...[...crates, total].map((row) => `| ${row.name} | ${row.count} | ${row.covered} | ${percent(row)} |`)].join("\n");

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  try {
    const root = process.argv[2] ?? process.cwd();
    // rt-servo-host is its own workspace, so the run never measures it.
    const known = readdirSync(`${root}/crates`).filter((name) => name !== "rt-servo-host");
    process.stdout.write(`${table(summarize(JSON.parse(readFileSync(0, "utf8")), root, known))}\n`);
  } catch (error) {
    console.error(`coverage-summary: ${error.message}`);
    process.exit(1);
  }
}
