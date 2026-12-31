// SPDX-License-Identifier: AGPL-3.0-or-later
// Guards two UI rules from CLAUDE.md: no disclaimers in the GUI, and no
// control that cannot work. Interop limits belong in docs/interop.md.

import { readFileSync, readdirSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';

const src = join(import.meta.dirname, '..', '..');

function files(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const path = join(dir, e.name);
    if (e.isDirectory()) return files(path);
    const shown = e.name.endsWith('.svelte') || (e.name.endsWith('.ts') && !e.name.endsWith('.test.ts') && !e.name.endsWith('.gen.ts'));
    return shown ? [path] : [];
  });
}

/** Comments are for developers; only what can reach the screen is checked. */
function withoutComments(text: string): string {
  let left = text;
  for (let before = ''; before !== left; ) {
    before = left;
    left = left.replace(/<!--[\s\S]*?-->/g, '');
  }
  return left
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .replace(/^\s*\/\/.*$/gm, '');
}

const BANNED: [RegExp, string][] = [
  [/STscript/i, 'names STscript'],
  [/not runnable/i, 'marks a control as not runnable'],
  [/\b(do|does|will) not run\b/i, 'says something does not run'],
  [/\bkept (when imported|as imported|but not used)\b/i, 'explains what an import leaves unused'],
  [/\bnot (yet )?(supported|implemented|available yet)\b/i, 'says a feature is missing'],
  [/\bcoming soon\b/i, 'promises a feature'],
  [/\bunlike SillyTavern\b|\bSillyTavern's own\b/i, 'compares with SillyTavern'],
  [/<button[^>]*\sdisabled(=\{true\})?[\s>]/, 'has a button that is always disabled'],
];

describe('web client copy', () => {
  const all = files(src);

  it('finds the components', () => {
    expect(all.length).toBeGreaterThan(50);
  });

  it('has no disclaimers and no always-disabled buttons', () => {
    const found: string[] = [];
    for (const path of all) {
      const text = withoutComments(readFileSync(path, 'utf8'));
      for (const [pattern, why] of BANNED) {
        const m = pattern.exec(text);
        if (m) found.push(`${relative(src, path)} ${why}: "${m[0]}"`);
      }
    }
    expect(found).toEqual([]);
  });
});
