// SPDX-License-Identifier: AGPL-3.0-or-later
// A symbol typed as text shows as an empty box on a device whose fonts lack
// it, and a <details> summary gets the browser's own marker, which some
// webviews draw from a font. Controls use drawn icons (Icon.svelte) and the
// summary marker is drawn by app.css.

import { readFileSync, readdirSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';

const src = join(import.meta.dirname, '..', '..');

function svelteFiles(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const p = join(dir, e.name);
    return e.isDirectory() ? svelteFiles(p) : p.endsWith('.svelte') ? [p] : [];
  });
}

describe('symbols that need a font', () => {
  it('no button draws a more-menu with the typed character U+22EF', () => {
    const hits = svelteFiles(join(src, 'components')).filter((f) => readFileSync(f, 'utf8').includes('\u22ef'));
    expect(hits.map((f) => relative(src, f))).toEqual([]);
  });

  it('the icon set has a drawn "more" icon', () => {
    expect(readFileSync(join(src, 'components/ui/Icon.svelte'), 'utf8')).toMatch(/\n\s+more:/);
  });

  it('app.css hides the browser marker of every summary and draws its own', () => {
    const css = readFileSync(join(src, 'app.css'), 'utf8');
    expect(css).toMatch(/summary::-webkit-details-marker\s*\{\s*display:\s*none/);
    expect(css).toMatch(/summary[^{]*::before/);
  });
});
