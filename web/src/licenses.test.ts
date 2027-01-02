// SPDX-License-Identifier: AGPL-3.0-or-later
// The web client's libraries ask for their copyright and license text to go
// with copies (#1325). The list comes from what the builds bundled, so it
// cannot go stale and does not leave out a dev dependency that ships.

import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { packageOf } from './bundled-packages.ts';

const script = join(import.meta.dirname, '..', 'scripts', 'licenses.mjs');
const web = join(import.meta.dirname, '..');

function run(dir: string) {
  return spawnSync(process.execPath, [script, dir], { encoding: 'utf8' });
}

function fixture(
  packages: Record<string, object>,
  files: Record<string, string>,
  bundled: Record<string, string[]>,
): string {
  const dir = mkdtempSync(join(tmpdir(), 'rt-licenses-'));
  writeFileSync(join(dir, 'package-lock.json'), JSON.stringify({ lockfileVersion: 3, packages: { '': {}, ...packages } }));
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(join(dir, path, '..'), { recursive: true });
    writeFileSync(join(dir, path), text);
  }
  mkdirSync(join(dir, 'dist', '.bundled'), { recursive: true });
  for (const [build, paths] of Object.entries(bundled)) {
    writeFileSync(join(dir, 'dist', '.bundled', `${build}.json`), JSON.stringify(paths));
  }
  return dir;
}

describe('packageOf', () => {
  it('names the package folder of a module, helpers the build adds included', () => {
    const at = (p: string) => join(web, p);
    expect(packageOf(at('node_modules/svelte/src/index.js'))).toBe('node_modules/svelte');
    expect(packageOf(at('node_modules/@popperjs/core/lib/x.js?commonjs'))).toBe('node_modules/@popperjs/core');
    expect(packageOf(at('node_modules/a/node_modules/b/i.js'))).toBe('node_modules/a/node_modules/b');
    expect(packageOf('\0vite/preload-helper.js')).toBe('node_modules/vite');
    expect(packageOf('\0rolldown/runtime.js')).toBe('node_modules/rolldown');
    expect(packageOf('\0@oxc-project+runtime@0.164.0/helpers/esm/get.js')).toBe('virtual/@oxc-project/runtime@0.164.0');
    expect(packageOf(at('src/app.svelte.ts'))).toBeUndefined();
  });
});

describe('web library licenses', () => {
  it('prints the license of each bundled package, dev-only or not, and nothing that was not bundled', () => {
    const dir = fixture(
      {
        'node_modules/runtime-lib': { version: '1.2.3', license: 'MIT', dev: true },
        'node_modules/@scope/two': { version: '0.1.0', license: 'BSD-2-Clause' },
        'node_modules/listed-only': { version: '9.9.9', license: 'MIT' },
        'node_modules/tool': { version: '9.9.9', license: 'MIT', dev: true },
      },
      {
        'node_modules/runtime-lib/LICENSE.md': 'Copyright (c) Runtime Author',
        'node_modules/@scope/two/LICENSE': 'Copyright (c) Scope Author',
        'node_modules/listed-only/LICENSE': 'Copyright (c) Listed Author',
        'node_modules/tool/LICENSE': 'Copyright (c) Tool Author',
      },
      { main: ['node_modules/runtime-lib', 'node_modules/@scope/two'], 'st-host': ['node_modules/@scope/two'], connect: [] },
    );
    const r = run(dir);
    expect(r.status).toBe(0);
    expect(r.stdout).toContain('runtime-lib 1.2.3 (MIT)');
    expect(r.stdout).toContain('Copyright (c) Runtime Author');
    expect(r.stdout.match(/@scope\/two 0\.1\.0/g)).toHaveLength(1);
    expect(r.stdout).toContain('Copyright (c) Scope Author');
    expect(r.stdout).not.toContain('Listed Author');
    expect(r.stdout).not.toContain('Tool Author');
  });

  it('fails when a bundled package has no license file, so the gap is not shipped', () => {
    const dir = fixture(
      { 'node_modules/bare': { version: '1.0.0', license: 'MIT' } },
      {},
      { main: ['node_modules/bare'], 'st-host': [], connect: [] },
    );
    const r = run(dir);
    expect(r.status).not.toBe(0);
    expect(r.stderr).toContain('bare');
  });

  it('fails when one of the three builds left no list', () => {
    const dir = fixture({}, {}, { main: [], 'st-host': [] });
    const r = run(dir);
    expect(r.status).not.toBe(0);
    expect(r.stderr).toContain('connect');
  });

  it('fails when the build left no list of what it bundled', () => {
    const dir = fixture({}, {}, {});
    rmSync(join(dir, 'dist'), { recursive: true });
    expect(run(dir).status).not.toBe(0);
  });

  it('lists what the real build bundles: Svelte, the compiler helpers, and the libraries only the island host uses', () => {
    const dist = join(mkdtempSync(join(tmpdir(), 'rt-dist-')), 'dist');
    const { VITEST: _v, VITEST_WORKER_ID: _w, VITEST_POOL_ID: _p, ...env } = process.env;
    const build = spawnSync(process.execPath, [join(web, 'node_modules', 'vite', 'bin', 'vite.js'), 'build'], {
      cwd: web,
      encoding: 'utf8',
      env: { ...env, NODE_ENV: 'production', RT_WEB_DIST: dist },
    });
    expect(build.status).toBe(0);
    // Into the folder asked for, not web/dist: a test run must not replace the client that ships.
    expect(existsSync(join(dist, 'index.html'))).toBe(true);
    expect(existsSync(join(dist, 'connect.html'))).toBe(true);
    expect(existsSync(join(dist, 'st-host', 'host.js'))).toBe(true);
    const r = spawnSync(process.execPath, [script, web], { encoding: 'utf8', env: { ...env, RT_WEB_DIST: dist } });
    expect(r.status).toBe(0);
    for (const name of ['svelte', 'markdown-it', 'entities', 'jquery', 'droll', 'dompurify', '@popperjs/core']) {
      expect(r.stdout).toContain(`\n${name} `);
    }
    expect(r.stdout).toContain('Permission is hereby granted');
    // The compiler's helpers are Babel's, under Sebastian McKenzie's copyright.
    expect(r.stdout).toContain('\n@oxc-project/runtime ');
    expect(r.stdout).toContain('Sebastian McKenzie');
    // Listed in the lock file as a dependency, but in no built file.
    expect(r.stdout).not.toContain('\nargparse ');
  }, 120_000);
});
