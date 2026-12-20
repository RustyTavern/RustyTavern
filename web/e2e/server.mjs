// SPDX-License-Identifier: AGPL-3.0-or-later
// Starts a server for the browser tests on a fresh scratch folder with a few
// synthetic chats (the same shapes as the seed script in docs/development.md).
// RT_BIN picks the binary; the default is the workspace's debug build.

import { spawn, spawnSync } from 'node:child_process';
import { mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { deflateSync } from 'node:zlib';

const here = dirname(fileURLToPath(import.meta.url));
const exe = process.platform === 'win32' ? 'rustytavern.exe' : 'rustytavern';
const bin = process.env.RT_BIN ?? resolve(here, '../../target/debug', exe);
const port = process.env.RT_E2E_PORT ?? '8810';

const crcTable = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
function crc32(buf) {
  let c = 0xffffffff;
  for (const b of buf) c = crcTable[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}
function chunk(kind, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(kind, 'latin1'), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body));
  return Buffer.concat([len, body, crc]);
}
function cardPng(name) {
  const card = {
    spec: 'chara_card_v2',
    spec_version: '2.0',
    data: { name, description: `Synthetic test character ${name}.`, first_mes: `Hello, I am ${name}.`, tags: [], creator: 'seed' },
  };
  const ihdr = Buffer.from([0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0]);
  const text = Buffer.concat([Buffer.from('chara\0', 'latin1'), Buffer.from(Buffer.from(JSON.stringify(card)).toString('base64'), 'latin1')]);
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('tEXt', text),
    chunk('IDAT', deflateSync(Buffer.from([0, 40, 80, 120]))),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}
function line(name, isUser, minute, mes) {
  const send_date = `2026-01-01T00:${String(minute).padStart(2, '0')}:00.000Z`;
  return JSON.stringify({ name, is_user: isUser, is_system: false, send_date, mes, extra: {} });
}

// One folder per port, emptied at the start: Playwright may end this script
// with a signal it cannot clean up after.
const root = join(tmpdir(), `rt-e2e-${port}`);
rmSync(root, { recursive: true, force: true });
const st = join(root, 'st');
const data = join(root, 'data');
mkdirSync(join(st, 'characters'), { recursive: true });
for (let i = 0; i < 3; i++) {
  const name = `Seed ${i}`;
  writeFileSync(join(st, 'characters', `${name}.png`), cardPng(name));
  mkdirSync(join(st, 'chats', name), { recursive: true });
  const rows = [JSON.stringify({ user_name: 'You', character_name: name, chat_metadata: {} }), line(name, false, 0, `Hello, I am ${name}.`)];
  for (let m = 1; m <= 6; m++) rows.push(m % 2 ? line('You', true, m, `Message ${m}.`) : line(name, false, m, `Reply ${m}.`));
  writeFileSync(join(st, 'chats', name, 'first.jsonl'), rows.join('\n') + '\n');
}

const seeded = spawnSync(bin, ['--data-dir', data, 'import-st', st], { stdio: 'inherit' });
if (seeded.status !== 0) {
  console.error(`import-st failed. Build the server first (cargo build -p rt-server) or set RT_BIN.`);
  process.exit(1);
}
const server = spawn(bin, ['--data-dir', data, '--headless', '--port', port], { stdio: 'inherit' });
// Playwright stops this script when the tests end; the server goes with it.
const stop = () => server.kill();
process.on('SIGTERM', stop);
process.on('SIGINT', stop);
process.on('exit', stop);
server.on('exit', (code) => process.exit(code ?? 0));
