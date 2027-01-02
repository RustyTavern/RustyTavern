// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Writes the license texts of the packages the web client's files contain:
//
//   node scripts/licenses.mjs [web-folder] [output-file]
//
// Without an output file the text goes to stdout. With one, the lists the
// builds left in dist/.bundled are removed afterwards, so they are not
// embedded or shipped.
//
// The packages come from what the builds bundled (src/bundled-packages.ts),
// not from the lock file: Svelte is a dev dependency and still ships, and a
// library no file uses needs no text. The lock file gives version and license.
// A bundled package without a license file is an error: its license asks for
// the text to go with copies (#1325), so the build stops instead of shipping
// the gap.
import { readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const root = resolve(process.argv[2] ?? '.');
const output = process.argv[3];
const lock = JSON.parse(readFileSync(join(root, 'package-lock.json'), 'utf8'));

const listed = join(root, 'dist', '.bundled');
let builds;
try {
  builds = readdirSync(listed).filter((f) => f.endsWith('.json'));
} catch {
  builds = [];
}
if (builds.length === 0) {
  console.error('No list of bundled packages in dist/.bundled. Run vite build first.');
  process.exit(1);
}
const paths = [...new Set(builds.flatMap((f) => JSON.parse(readFileSync(join(listed, f), 'utf8'))))];

const out = [
  'Licenses of the libraries in the web client',
  '',
  'RustyTavern itself is AGPL-3.0-or-later (see LICENSE). The web client contains',
  'the libraries below, each under its own license.',
];
const problems = [];
const packages = paths
  .map((path) => ({ path, name: path.slice(path.lastIndexOf('node_modules/') + 13), pkg: lock.packages[path] }))
  .sort((a, b) => a.name.localeCompare(b.name));
for (const { path, name, pkg } of packages) {
  if (!pkg) {
    problems.push(`${name} (not in package-lock.json)`);
    continue;
  }
  const files = readdirSync(join(root, path)).filter((f) => /^(licen[cs]e|copying)/i.test(f)).sort();
  if (files.length === 0) {
    problems.push(`${name} (no license file)`);
    continue;
  }
  out.push('', '='.repeat(72), `${name} ${pkg.version} (${pkg.license ?? 'see text'})`, '='.repeat(72));
  for (const f of files) out.push('', readFileSync(join(root, path, f), 'utf8').trimEnd());
}
if (problems.length > 0) {
  console.error(`No license text for: ${problems.join(', ')}. Add its text here or replace the library.`);
  process.exit(1);
}
const text = out.join('\n') + '\n';
if (output) {
  writeFileSync(resolve(root, output), text);
  rmSync(listed, { recursive: true, force: true });
} else {
  process.stdout.write(text);
}
