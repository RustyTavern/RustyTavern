// SPDX-License-Identifier: AGPL-3.0-or-later
// Rules for the English catalog itself.

import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test } from 'vitest';
import { en } from './en';
import { isPlural, keysOf, lookup } from './format';
import { around, fmt, locale, setLocale, slots, t } from './index.svelte';
import type { Tree } from './types';

const SRC = join(dirname(fileURLToPath(import.meta.url)), '..', '..');

function sources(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const p = join(dir, e.name);
    if (e.isDirectory()) return p.endsWith(join('lib', 'i18n')) ? [] : sources(p);
    return /\.(ts|svelte)$/.test(e.name) && !e.name.endsWith('.test.ts') ? [p] : [];
  });
}

test('keys are lower camelCase segments and groups never look like plurals', () => {
  const walk = (tree: Tree, path: string[]) => {
    for (const [k, v] of Object.entries(tree)) {
      expect(k, [...path, k].join('.')).toMatch(/^[a-z][A-Za-z0-9]*$/);
      if (typeof v !== 'string' && !isPlural(v)) {
        expect(Object.keys(v), `${[...path, k].join('.')} is a group with an "other" key`).not.toContain('other');
        walk(v, [...path, k]);
      }
    }
  };
  walk(en, []);
});

test('every message is used somewhere in web/src', () => {
  const code = sources(SRC)
    .map((p) => readFileSync(p, 'utf8'))
    .join('\n');
  // errors.server keys are named after server error codes and looked up at
  // runtime; their type ties them to ErrorCode instead (en/errors.ts).
  const unused = keysOf(en).filter(
    (k) => !k.startsWith('errors.server.') && !code.includes(`'${k}'`) && !code.includes(`"${k}"`),
  );
  expect(unused, 'Remove these from the catalog or use them').toEqual([]);
});

test('t() reads the current locale and falls back to English', async () => {
  expect(t('common.error.network')).toBe(lookup(en, 'common.error.network'));
  await setLocale('en-XA');
  expect(locale()).toBe('en-XA');
  expect(t('common.error.network')).toMatch(/^\[Çóúļð/);
  for (const tag of ['__proto__', 'constructor', 'toString']) {
    await setLocale(tag);
    expect(locale()).toBe('en');
  }
  await setLocale('xx-unknown');
  expect(locale()).toBe('en');
  expect(t('common.error.network')).toBe(lookup(en, 'common.error.network'));
});

test('fmt follows the locale', async () => {
  expect(fmt.number(1234.5)).toBe('1,234.5');
  expect(fmt.relative(Date.now() - 3 * 60_000)).toBe('3 minutes ago');
  expect(fmt.relative(Date.now() + 86_400_000 * 1.2)).toBe('tomorrow');
  const d = new Date(Date.UTC(2026, 11, 20, 12));
  expect(fmt.date(d, { dateStyle: 'medium', timeZone: 'UTC' })).toBe('Dec 20, 2026');
});

test('around() splits a message at one placeholder', () => {
  expect(around('settings.jsonl.writingTo', 'folder', { folder: '' })).toEqual(['Writing to ', '.']);
  expect(around('settings.jsonl.willWrite', 'folder', { count: 1234, folder: '' })).toEqual([
    '1,234 chats will be written to ',
    ', then kept up to date.',
  ]);
});

test('slots() splits a message at several placeholders, in message order', () => {
  expect(slots('settings.devices.localOnly.listen', ['env', 'command'], { command: '', env: '' })).toEqual([
    { text: 'Start RustyTavern listening on the network: ', slot: null },
    { text: '', slot: 'command' },
    { text: ' (or set ', slot: null },
    { text: '', slot: 'env' },
    { text: ').', slot: null },
  ]);
});
