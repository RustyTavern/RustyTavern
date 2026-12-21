// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { guardTree, watchCredentials } from './credentials';

const ATTRS = ['data-1p-ignore', 'data-lpignore', 'data-bwignore'];

describe('credentials guard', () => {
  it('marks non-login fields, including API key and textarea', () => {
    const root = document.createElement('div');
    root.innerHTML = '<form><input name="a"><input type="password"><textarea></textarea></form>';
    guardTree(root);
    for (const el of root.querySelectorAll('input, textarea, form')) {
      for (const a of ATTRS) expect(el.getAttribute(a)).toBe('true');
      expect(el.getAttribute('autocomplete')).toBe('off');
    }
  });

  it('leaves credential fields alone', () => {
    const root = document.createElement('div');
    root.innerHTML = '<form data-credential><input autocomplete="username"><input type="password" autocomplete="current-password"></form>';
    guardTree(root);
    for (const el of root.querySelectorAll('input, form')) expect(el.hasAttribute('data-1p-ignore')).toBe(false);
  });

  it('guards fields added later', async () => {
    const root = document.createElement('div');
    const stop = watchCredentials(root);
    root.innerHTML = '<input id="x">';
    await Promise.resolve();
    expect(root.querySelector('#x')!.getAttribute('data-1p-ignore')).toBe('true');
    stop();
  });
});

// Every password field in the source must be a declared credential or be an
// API-key style field; this fails if someone adds a login-looking field
// without deciding which it is.
function walk(dir: string): string[] {
  return readdirSync(dir).flatMap((f) => {
    const p = join(dir, f);
    return statSync(p).isDirectory() ? walk(p) : p.endsWith('.svelte') ? [p] : [];
  });
}

describe('password fields in source', () => {
  it('only login and account password fields use credential autocomplete', () => {
    for (const file of walk('src')) {
      for (const m of readFileSync(file, 'utf8').matchAll(/<input[^>]*type="password"[^>]*>/g)) {
        const tag = m[0];
        const credential = /autocomplete="(current-password|new-password)"/.test(tag);
        const ignored = /autocomplete="off"/.test(tag);
        expect(credential || ignored, `${file}: ${tag}`).toBe(true);
        if (credential) expect(/data-credential/.test(tag) || /data-credential/.test(readFileSync(file, 'utf8')), file).toBe(true);
      }
    }
  });
});
