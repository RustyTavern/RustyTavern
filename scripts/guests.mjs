// SPDX-License-Identifier: AGPL-3.0-or-later

// The hash of what a server extension in this repository is built from.
// Usage: node scripts/guests.mjs <folder>

import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');

export function sources(folder) {
  const hash = createHash('sha256');
  for (const file of [`${folder}/Cargo.toml`, `${folder}/Cargo.lock`, `${folder}/src/lib.rs`, 'sdk/server/wit/extension.wit']) {
    // A checkout on Windows can have other line ends.
    hash.update(readFileSync(join(root, file), 'utf8').replaceAll('\r\n', '\n'));
    hash.update('\0');
  }
  return hash.digest('hex');
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) console.log(sources(process.argv[2]));
