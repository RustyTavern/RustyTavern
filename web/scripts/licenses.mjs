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

const listed = join(process.env.RT_WEB_DIST ? resolve(process.env.RT_WEB_DIST) : join(root, 'dist'), '.bundled');
let builds;
try {
  builds = readdirSync(listed).filter((f) => f.endsWith('.json'));
} catch {
  builds = [];
}
// One list for each of the three builds; a missing one would leave out the
// packages only that build uses.
const absent = ['main', 'st-host', 'connect'].filter((b) => !builds.includes(`${b}.json`));
if (absent.length > 0) {
  console.error(`No list of bundled packages for the ${absent.join(', ')} build in dist/.bundled. Run vite build first.`);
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
  .map((path) => {
    // "virtual/@scope/name@version": a package that is in no lock file and whose
    // text is kept in scripts/licenses/.
    const virtual = /^virtual\/((@[^/]+)\/([^@]+))@(.+)$/.exec(path);
    if (virtual) {
      return { path, name: virtual[1], kept: `${virtual[2]}__${virtual[3]}.LICENSE`, pkg: { version: virtual[4], license: 'MIT' } };
    }
    return { path, name: path.slice(path.lastIndexOf('node_modules/') + 13), pkg: lock.packages[path] };
  })
  .sort((a, b) => a.name.localeCompare(b.name));
for (const { path, name, pkg, kept } of packages) {
  if (!pkg) {
    problems.push(`${name} (not in package-lock.json)`);
    continue;
  }
  if (kept) {
    try {
      const text = readFileSync(join(root, 'scripts', 'licenses', kept), 'utf8').trimEnd();
      out.push('', '='.repeat(72), `${name} ${pkg.version} (${pkg.license})`, '='.repeat(72), '', text);
    } catch {
      problems.push(`${name} (no scripts/licenses/${kept})`);
    }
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
