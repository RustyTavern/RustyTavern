// SPDX-License-Identifier: AGPL-3.0-or-later
// The web client's libraries ask for their copyright and license text to go
// with copies (#1325). The list comes from the lock file so it cannot go stale.

import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const script = join(import.meta.dirname, '..', 'scripts', 'licenses.mjs');
const web = join(import.meta.dirname, '..');

function run(dir: string) {
  return spawnSync(process.execPath, [script, dir], { encoding: 'utf8' });
}

function fixture(packages: Record<string, object>, files: Record<string, string>): string {
  const dir = mkdtempSync(join(tmpdir(), 'rt-licenses-'));
  writeFileSync(join(dir, 'package-lock.json'), JSON.stringify({ lockfileVersion: 3, packages: { '': {}, ...packages } }));
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(join(dir, path, '..'), { recursive: true });
    writeFileSync(join(dir, path), text);
  }
  return dir;
}

describe('web library licenses', () => {
  it('prints name, version, license and text of each shipped library, not the dev tools', () => {
    const dir = fixture(
      {
        'node_modules/shipped': { version: '1.2.3', license: 'MIT' },
        'node_modules/@scope/two': { version: '0.1.0', license: 'BSD-2-Clause' },
        'node_modules/tool': { version: '9.9.9', license: 'MIT', dev: true },
      },
      {
        'node_modules/shipped/LICENSE': 'Copyright (c) Shipped Author',
        'node_modules/@scope/two/LICENSE.md': 'Copyright (c) Scope Author',
        'node_modules/tool/LICENSE': 'Copyright (c) Tool Author',
      },
    );
    const r = run(dir);
    expect(r.status).toBe(0);
    expect(r.stdout).toContain('shipped 1.2.3 (MIT)');
    expect(r.stdout).toContain('Copyright (c) Shipped Author');
    expect(r.stdout).toContain('@scope/two 0.1.0 (BSD-2-Clause)');
    expect(r.stdout).toContain('Copyright (c) Scope Author');
    expect(r.stdout).not.toContain('Tool Author');
  });

  it('fails when a shipped library has no license file, so the gap is not shipped', () => {
    const dir = fixture({ 'node_modules/bare': { version: '1.0.0', license: 'MIT' } }, {});
    const r = run(dir);
    expect(r.status).not.toBe(0);
    expect(r.stderr).toContain('bare');
  });

  it('covers the real lock file, including the libraries named in #1325', () => {
    const r = run(web);
    expect(r.status).toBe(0);
    for (const name of ['markdown-it', 'jquery', '@popperjs/core', 'entities', 'droll']) {
      expect(r.stdout).toContain(`${name} `);
    }
    expect(r.stdout).toContain('Permission is hereby granted');
  });
});
