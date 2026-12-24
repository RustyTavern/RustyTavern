// SPDX-License-Identifier: AGPL-3.0-or-later
// Every text box gets the shared field style. An <input> with no type
// attribute is a text box but matches no `input[type=...]` rule, so the base
// rule must name it; a typed input must be a type the base rule styles or one
// that is not a text box.

import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const src = join(import.meta.dirname, '..', '..');
const css = readFileSync(join(src, 'app.css'), 'utf8');
const rule = css.slice(css.indexOf("input[type='text']"), css.indexOf('{', css.indexOf("input[type='text']")));

const NOT_TEXT = new Set(['checkbox', 'radio', 'range', 'file', 'color', 'hidden', 'button', 'submit']);

function files(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? files(join(dir, e.name)) : e.name.endsWith('.svelte') ? [join(dir, e.name)] : [],
  );
}

describe('text inputs', () => {
  it('the base rule styles an input with no type', () => {
    expect(rule).toContain('input:not([type])');
  });

  it('every typed input is styled by the base rule or is not a text box', () => {
    const bad: string[] = [];
    for (const f of files(src)) {
      for (const m of readFileSync(f, 'utf8').matchAll(/<input\b[^>]*?\btype=["']([\w-]+)["']/g)) {
        const type = m[1]!;
        if (!NOT_TEXT.has(type) && !rule.includes(`input[type='${type}']`)) bad.push(`${f}: ${type}`);
      }
    }
    expect(bad).toEqual([]);
  });
});
