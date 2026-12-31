// SPDX-License-Identifier: AGPL-3.0-or-later

import assert from 'node:assert/strict';
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { add, check, loads, newerThan } from './windows-libraries.mjs';

const tmp = mkdtempSync(join(tmpdir(), 'rt-libraries-'));
after(() => rmSync(tmp, { recursive: true }));

/** A Windows program with nothing in it but the lists of libraries it loads. */
function program(libraries, later = []) {
  const file = Buffer.alloc(0x1000);
  const [pe, optional, table, data, base] = [0x80, 0x98, 0x188, 0x200, 0x3000];
  file.write('MZ');
  file.writeUInt32LE(pe, 0x3c);
  file.write('PE\0\0', pe);
  file.writeUInt16LE(1, pe + 6);
  file.writeUInt16LE(table - optional, pe + 20);
  file.writeUInt16LE(0x20b, optional);
  file.writeUInt32LE(16, optional + 108);
  file.writeUInt32LE(base, table + 12);
  file.writeUInt32LE(file.length - data, table + 16);
  file.writeUInt32LE(data, table + 20);
  let text = 0x900;
  for (const [directory, size, name, start, names] of [[1, 20, 12, 0x200, libraries], [13, 32, 4, 0x500, later]]) {
    if (names.length) file.writeUInt32LE(base + start - data, optional + 112 + directory * 8);
    names.forEach((library, i) => {
      file.writeUInt32LE(base + text - data, start + i * size + name);
      text += file.write(`${library}\0`, text);
    });
  }
  return file;
}

function release(name, files) {
  const folder = join(tmp, name);
  mkdirSync(join(folder, 'lib'), { recursive: true });
  for (const [file, bytes] of Object.entries(files)) writeFileSync(join(folder, file), bytes);
  return folder;
}

const runtime = release('runtime', {
  'vcruntime140.dll': program(['KERNEL32.dll', 'api-ms-win-crt-runtime-l1-1-0.dll']),
  'msvcp140.dll': program(['VCRUNTIME140.dll', 'KERNEL32.dll']),
  'concrt140.dll': program(['KERNEL32.dll']),
});

test('finds the libraries loaded at the start and later', () => {
  assert.deepEqual(loads(program(['USER32.dll', 'VCRUNTIME140.dll'], ['MSVCP140.dll'])), [
    'msvcp140.dll', 'user32.dll', 'vcruntime140.dll',
  ]);
  assert.throws(() => loads(Buffer.from('#!/bin/sh')), /not a Windows program/);
});

test('names a program that needs what Windows does not have', () => {
  const folder = release('bare', {
    'rustytavern.exe': program(['KERNEL32.dll', 'VCRUNTIME140.dll']),
    'lib/rustytavern-servo.exe': program(['KERNEL32.dll', 'api-ms-win-crt-heap-l1-1-0.dll']),
  });
  assert.deepEqual(check(folder), ['rustytavern.exe needs vcruntime140.dll, which Windows does not come with']);
});

test('a library in the other folder does not help', () => {
  const folder = release('elsewhere', {
    'rustytavern.exe': program(['VCRUNTIME140.dll']),
    'vcruntime140.dll': program(['KERNEL32.dll']),
    'lib/rustytavern-servo.exe': program(['VCRUNTIME140.dll']),
  });
  assert.equal(check(folder).length, 1);
  assert.match(check(folder)[0], /servo/);
});

test('puts what is missing next to each program, and no more', () => {
  const folder = release('added', {
    'rustytavern.exe': program(['VCRUNTIME140.dll']),
    // Loads msvcp140.dll, which loads vcruntime140.dll.
    'lib/rustytavern-servo.exe': program(['MSVCP140.dll']),
  });
  assert.equal(add(folder, runtime).length, 3);
  for (const file of ['vcruntime140.dll', 'lib/msvcp140.dll', 'lib/vcruntime140.dll']) {
    assert.ok(existsSync(join(folder, file)), file);
  }
  assert.ok(!existsSync(join(folder, 'msvcp140.dll')));
  assert.ok(!existsSync(join(folder, 'lib/concrt140.dll')));
  assert.deepEqual(check(folder), []);
});

test('a library that no program lists is checked too', () => {
  const folder = release('by-name', {
    'rustytavern.exe': program(['KERNEL32.dll']),
    'lib/drawing.dll': program(['MSVCP140.dll']),
  });
  assert.match(check(folder)[0], /drawing\.dll needs msvcp140\.dll/);
});

test('only accepts the parts of Windows that are listed', () => {
  const folder = release('newer-windows', {
    'rustytavern.exe': program(['api-ms-win-core-synch-l1-2-0.dll', 'api-ms-win-made-up-l9-9-9.dll']),
  });
  assert.match(check(folder)[0], /needs api-ms-win-made-up-l9-9-9\.dll, /);
});

test('finds a program built with a newer Visual C++ than the runtime', () => {
  const built = program(['KERNEL32.dll']);
  built[0x98 + 2] = 14;
  built[0x98 + 3] = 52;
  const folder = release('built', { 'rustytavern.exe': built });
  assert.deepEqual(newerThan(folder, '14.52.37025'), []);
  assert.deepEqual(newerThan(folder, '14.51.99999'), [join(folder, 'rustytavern.exe')]);
});

test('a folder without programs is a mistake', () => {
  assert.throws(() => check(release('empty', {})), /no programs/);
});
