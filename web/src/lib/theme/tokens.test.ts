// SPDX-License-Identifier: AGPL-3.0-or-later
// Holds the theme variables together: the built-in themes are readable and
// complete, and no component goes around them with a color, font, text size
// or radius of its own.

import { readFileSync, readdirSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';
import { contrast, toHex } from './color';
import { COLORS } from './themes';

const src = join(import.meta.dirname, '..', '..');
const css = readFileSync(join(src, 'app.css'), 'utf8');

function block(selector: string): Record<string, string> {
  const at = css.indexOf(`${selector} {`);
  expect(at, selector).toBeGreaterThan(-1);
  const body = css.slice(at, css.indexOf('\n}', at));
  return Object.fromEntries([...body.matchAll(/--([\w-]+): (#[0-9a-f]{6});/g)].map((m) => [m[1]!, m[2]!]));
}

const dark = block(':root');
const light = block(":root:where([data-theme='light'])");

/** `--field-border`, a mix of two theme colors, so it follows imported themes. */
function fieldBorder(theme: Record<string, string>): string {
  const m = css.match(/--field-border: color-mix\(in srgb, var\(--([\w-]+)\) (\d+)%, var\(--([\w-]+)\)\);/);
  expect(m, '--field-border').not.toBeNull();
  const part = (name: string, i: number) => parseInt(theme[name]!.slice(i, i + 2), 16);
  return toHex([1, 3, 5].map((i) => (part(m![1]!, i) * Number(m![2])) / 100 + part(m![3]!, i) * (1 - Number(m![2]) / 100)));
}

const READ = ['text', 'muted', 'accent', 'danger', 'ok', 'quote', 'em'];
const SURFACES = ['bg', 'bg-2', 'panel', 'panel-2', 'user-bg'];

describe.each([
  ['dark', dark],
  ['light', light],
])('the %s theme', (_, theme) => {
  it('sets every color a theme can set', () => {
    expect(COLORS.filter((c) => !theme[c])).toEqual([]);
  });

  it('meets WCAG AA for text on every surface', () => {
    const pairs = [...READ.flatMap((t) => SURFACES.map((s) => [t, s])), ['text', 'danger-bg'], ['text', 'warn-bg'], ['on-accent', 'accent-2']];
    const low = pairs.map(([t, s]) => ({ t, s, c: contrast(theme[t!]!, theme[s!]!) })).filter((p) => p.c < 4.5);
    expect(low).toEqual([]);
  });

  it('draws text box borders that stand out on every surface', () => {
    const low = SURFACES.map((s) => ({ s, c: contrast(fieldBorder(theme), theme[s]!) })).filter((p) => p.c < 3);
    expect(low).toEqual([]);
  });
});

describe('message rows', () => {
  // Muted text and a speaker's own color are only just readable, so a row
  // that is faded as a whole takes them below WCAG AA.
  it('are never faded as a whole', () => {
    const row = readFileSync(join(src, 'components', 'chat', 'MessageRow.svelte'), 'utf8');
    expect([...row.matchAll(/^\s*\.msg[\w.]*\s*{[^}]*\bopacity:[^}]*}/gm)].map((m) => m[0].trim())).toEqual([]);
  });
});

describe('the brand colors', () => {
  it('use the rust accent with gold speech in both themes', () => {
    expect([dark.accent, dark['accent-2'], dark.quote]).toEqual(['#d97a3a', '#a85a26', '#ecd58c']);
    expect([light.accent, light['accent-2'], light.quote]).toEqual(['#a34d17', '#a85a26', '#5f5200']);
  });

  it('keeps links in messages underlined, since the accent no longer stands apart by hue alone', () => {
    expect(css).not.toMatch(/(^|\n)(\.md )?a\s*{[^}]*text-decoration:\s*none/);
  });
});

function svelteFiles(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const path = join(dir, e.name);
    return e.isDirectory() ? svelteFiles(path) : e.name.endsWith('.svelte') ? [path] : [];
  });
}

const LITERAL: [RegExp, string][] = [
  [/(?:^|[\s:,(])#[0-9a-f]{3,8}\b|\b(?:rgba?|hsla?|oklch|oklab|lab|lch|hwb)\(/i, 'a color'],
  [/(?:color|background|border(?:-\w+)*|outline|fill|stroke|box-shadow)\s*:[^;}]*\b(?:white|black|red|green|blue|yellow|orange|purple|pink|brown|gr[ae]y|silver|gold|crimson|tomato)\b/i, 'a color'],
  [/font-size:\s*(?:calc\()?[\d.]+(?:px|pt|rem)/, 'a font size'],
  [/font-family:(?!\s*(?:var\(|inherit))/, 'a font'],
  [/radius:[^;}]*\b[\d.]*[1-9]\d*(?:px|em)/, 'a radius'],
];

function literals(line: string): string[] {
  if (line.includes('theme-ignore:')) return [];
  return LITERAL.filter(([re]) => re.test(line)).map(([, what]) => what);
}

describe('component styles', () => {
  it('the check sees each kind of literal', () => {
    expect(literals('.a { color: #fff; }')).toEqual(['a color']);
    expect(literals('.a { background: rgb(0 0 0 / 0.5); }')).toEqual(['a color']);
    expect(literals('.a { border: 1px solid red; }')).toEqual(['a color']);
    expect(literals('.a { font-size: 12px; }')).toEqual(['a font size']);
    expect(literals('.a { font-family: monospace; }')).toEqual(['a font']);
    expect(literals('.a { border-radius: 8px 8px 0 0; }')).toEqual(['a radius']);
    expect(literals('.a { color: var(--text); font-size: 0.9em; border-radius: 50%; border-bottom-left-radius: 0; }')).toEqual([]);
  });

  it('take colors, fonts, text sizes and radii from the theme variables', () => {
    const found: string[] = [];
    for (const path of svelteFiles(src)) {
      const text = readFileSync(path, 'utf8');
      const style = text.lastIndexOf('<style');
      let at = 0;
      text.split('\n').forEach((line, i) => {
        const inStyle = style >= 0 && at >= style;
        const inMarkup = /\b(?:fill|stroke|style)="[^"]*(?:#[0-9a-f]{3}|rgb|font|radius)/i.test(line);
        if (inStyle || inMarkup) for (const what of literals(line.replace(/="/g, '=" '))) found.push(`${relative(src, path)}:${i + 1} sets ${what}. Use a variable from app.css.`);
        at += line.length + 1;
      });
    }
    expect(found).toEqual([]);
  });

  it('use only variables that exist', () => {
    const defined = new Set([...css.matchAll(/^\s*--([\w-]+):/gm)].map((m) => m[1]!));
    const found: string[] = [];
    for (const path of svelteFiles(src)) {
      const text = readFileSync(path, 'utf8');
      const own = new Set([...text.matchAll(/(?:style:|\s)--([\w-]+)\s*[:=]/g)].map((m) => m[1]!));
      for (const m of text.matchAll(/var\(--([\w-]+)/g)) if (!defined.has(m[1]!) && !own.has(m[1]!)) found.push(`${relative(src, path)}: --${m[1]}`);
    }
    expect(found).toEqual([]);
  });
});
