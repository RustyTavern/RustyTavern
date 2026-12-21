// SPDX-License-Identifier: AGPL-3.0-or-later
// The Servo window cannot open a native <select> picker on macOS or Linux
// (#234), so components use ui/Select.svelte instead.

import { readdirSync, readFileSync, statSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test } from 'vitest';

const COMPONENTS = join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'components');

function* svelteFiles(dir: string): Generator<string> {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) yield* svelteFiles(p);
    else if (name.endsWith('.svelte')) yield p;
  }
}

test('no component renders a native <select>', () => {
  const offenders = [...svelteFiles(COMPONENTS)].filter((p) => /<select[\s>]/.test(readFileSync(p, 'utf8')) && !p.endsWith('Select.svelte'));
  expect(offenders).toEqual([]);
});
