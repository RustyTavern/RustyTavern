// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Writes the license texts of the libraries the web client ships, to stdout:
//
//   node scripts/licenses.mjs [web-folder] > THIRD-PARTY-LICENSES.txt
//
// The list comes from package-lock.json (every package that is not only a
// development tool), so it cannot go stale. A shipped library without a
// license file is an error: its license asks for the text to go with copies
// (#1325), so the build stops instead of shipping the gap.
import { readFileSync, readdirSync } from 'node:fs';
import { join, resolve } from 'node:path';

const root = resolve(process.argv[2] ?? '.');
const lock = JSON.parse(readFileSync(join(root, 'package-lock.json'), 'utf8'));

const shipped = Object.entries(lock.packages)
  .filter(([path, pkg]) => path.startsWith('node_modules/') && !pkg.dev && !pkg.devOptional)
  .map(([path, pkg]) => ({ path, name: path.slice(path.lastIndexOf('node_modules/') + 13), pkg }))
  .sort((a, b) => a.name.localeCompare(b.name));

const out = [
  'Licenses of the libraries in the web client',
  '',
  'RustyTavern itself is AGPL-3.0-or-later (see LICENSE). The web client ships',
  'the libraries below, each under its own license.',
];
const missing = [];
for (const { path, name, pkg } of shipped) {
  const files = readdirSync(join(root, path)).filter((f) => /^(licen[cs]e|copying)/i.test(f)).sort();
  if (files.length === 0) {
    missing.push(name);
    continue;
  }
  out.push('', '='.repeat(72), `${name} ${pkg.version} (${pkg.license ?? 'see text'})`, '='.repeat(72));
  for (const f of files) out.push('', readFileSync(join(root, path, f), 'utf8').trimEnd());
}
if (missing.length > 0) {
  console.error(`No license file in: ${missing.join(', ')}. Add its text here or replace the library.`);
  process.exit(1);
}
process.stdout.write(out.join('\n') + '\n');
