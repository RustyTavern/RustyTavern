// SPDX-License-Identifier: AGPL-3.0-or-later
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, test } from 'vitest';
import { dialogs } from './dialog.svelte';

describe('dialogs', () => {
  test('confirm resolves with the answer and queues questions', async () => {
    const a = dialogs.confirm('first');
    const b = dialogs.confirm('second');
    expect(dialogs.current?.message).toBe('first');
    dialogs.current!.answer(true);
    expect(await a).toBe(true);
    expect(dialogs.current?.message).toBe('second');
    dialogs.current!.answer(false);
    expect(await b).toBe(false);
    expect(dialogs.current).toBeUndefined();
  });

  test('text trims, and empty or cancelled is null', async () => {
    const a = dialogs.text('name?');
    dialogs.current!.answer('  Ada ');
    expect(await a).toBe('Ada');
    const b = dialogs.text('name?');
    dialogs.current!.answer('   ');
    expect(await b).toBeNull();
    const c = dialogs.text('name?');
    dialogs.current!.answer(null);
    expect(await c).toBeNull();
  });

  test('choice gives the value picked, or null when closed', async () => {
    const choices = [{ value: 'a', label: 'A' }, { value: 'b', label: 'B' }];
    const a = dialogs.choice('which?', choices);
    expect(dialogs.current).toMatchObject({ kind: 'choice', choices });
    dialogs.current!.answer('b');
    expect(await a).toBe('b');
    const b = dialogs.choice('which?', choices);
    dialogs.current!.answer(null);
    expect(await b).toBeNull();
  });
});

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((n) => {
    const p = join(dir, n);
    if (statSync(p).isDirectory()) return sources(p);
    return /\.(svelte|ts)$/.test(n) && !/\.test\.ts$/.test(n) ? [p] : [];
  });
}

// Browser dialogs freeze the page and cannot be tested; use askConfirm and askText.
test('no native confirm(), prompt() or alert() in the web client', () => {
  const bad = sources('src').filter((f) => !f.endsWith('dialog.svelte.ts') && /(^|[^.\w])(confirm|prompt|alert)\(/.test(readFileSync(f, 'utf8').replace(/<!--[\s\S]*?-->|\/\/.*$/gm, '')));
  expect(bad).toEqual([]);
});
