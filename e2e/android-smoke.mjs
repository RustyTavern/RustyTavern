#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-or-later

// Runs the Android server binary on a connected emulator or phone and checks
// that it starts, serves the web client, saves a reply from the fake model
// and still has that reply after the process is killed. docs/android.md.
//
//   node e2e/android-smoke.mjs target/x86_64-linux-android/release/rustytavern
//
// Needs `adb` on the PATH with exactly one device (or ANDROID_SERIAL set).
// Everything it writes on the device is in one new folder, removed at the end.

import { execFileSync, spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import https from 'node:https';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { startFakeModel } from './fake-model.mjs';
import { Api } from './lib/api.ts';
import { seedStFolder } from './lib/seed.ts';
import { freePort, until } from './lib/server.ts';

const REPLY = 'The lantern flickers twice. Then the door opens.';
const DEVICE_PORT = 8811;

const binary = process.argv[2];
if (!binary) {
  console.error('usage: node e2e/android-smoke.mjs <rustytavern binary built for the device>');
  process.exit(2);
}

const adb = (...args) => execFileSync('adb', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim();
const shell = (command) => adb('shell', command);

function check(ok, what) {
  if (!ok) throw new Error(`Failed: ${what}`);
  console.log(`ok: ${what}`);
}

const dir = `/data/local/tmp/rt-smoke-${process.pid}`;
const local = mkdtempSync(join(tmpdir(), 'rt-android-'));
const port = await freePort();
const base = `http://127.0.0.1:${port}`;
const api = new Api(base);

let logs = '';
let pid = null;

/** Starts the server on the device and waits until it answers. */
async function start() {
  // `echo $$` then `exec` gives the server's own process id, so only this
  // process is ever stopped.
  const proc = spawn(
    'adb',
    ['shell', `cd ${dir} && echo "pid=$$" && NO_COLOR=1 RUST_LOG=info exec ./rustytavern --headless --data-dir ${dir}/data --port ${DEVICE_PORT} 2>&1`],
    { stdio: ['ignore', 'pipe', 'inherit'] },
  );
  let out = '';
  proc.stdout.on('data', (d) => {
    out += d;
    logs += d;
  });
  pid = await until('the server process id', () => /pid=(\d+)/.exec(out)?.[1], 30_000);
  await until(
    'the server to answer',
    () => {
      if (proc.exitCode !== null) throw new Error(`the server exited:\n${out}`);
      return api.get('/api/health');
    },
    60_000,
  );
}

function kill(signal) {
  if (pid) shell(`kill -${signal} ${pid}`);
  pid = null;
}

/** An HTTPS server whose certificate nobody trusts. */
async function untrustedHttps() {
  const key = join(local, 'key.pem');
  const cert = join(local, 'cert.pem');
  execFileSync('openssl', ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-keyout', key, '-out', cert, '-days', '1', '-subj', '/CN=localhost'], { stdio: 'ignore' });
  let answered = 0;
  const server = https.createServer({ key: readFileSync(key), cert: readFileSync(cert) }, (_req, res) => {
    answered += 1;
    res.end('{}');
  });
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
  return { server, port: server.address().port, answered: () => answered };
}

const fake = await startFakeModel({ kind: 'kobold', reply: REPLY, delayMs: 50 });
const tls = await untrustedHttps();
const reversed = [fake.port, tls.port];
let failed = false;
try {
  console.log(`Android ${shell('getprop ro.build.version.release')}, ${shell('getprop ro.product.cpu.abi')}, page size ${shell('getconf PAGE_SIZE')}`);

  const st = join(local, 'default-user');
  seedStFolder(st, { cards: 3, chats: 2, quickReplies: false });
  shell(`mkdir -p ${dir}`);
  adb('push', binary, `${dir}/rustytavern`);
  adb('push', st, `${dir}/st`);
  shell(`chmod 755 ${dir}/rustytavern`);
  adb('forward', `tcp:${port}`, `tcp:${DEVICE_PORT}`);
  // The device reaches the fake model on the same loopback address.
  for (const p of reversed) adb('reverse', `tcp:${p}`, `tcp:${p}`);

  shell(`cd ${dir} && ./rustytavern --data-dir ${dir}/data import-st ${dir}/st`);
  await start();
  check(true, 'imports a SillyTavern folder and starts');

  const page = await fetch(base);
  const html = await page.text();
  const asset = /\/assets\/[^"']+\.js/.exec(html)?.[0];
  check(page.ok && asset, 'serves the web client page');
  const js = await fetch(base + asset);
  check(js.ok && (await js.text()).length > 1000, 'serves the web client script');

  await api.addConnection(fake.url);
  const chat = (await api.get('/api/chats')).find((c) => c.members.includes('Seed 000'));
  await api.post(`/api/chats/${chat.id}/messages`, { text: 'Knock on the door.' });
  await api.post(`/api/chats/${chat.id}/generate`, { kind: 'new' });
  const saved = async () => JSON.stringify(await api.get(`/api/chats/${chat.id}`)).includes(REPLY);
  await until('the reply to be saved', saved, 30_000);
  check(fake.requests.length === 1, 'saves a reply from the fake model');

  // Android has no certificate folder rustls knows about, so checking one is
  // where a wrong setup shows (crates/rt-http).
  const url = `https://127.0.0.1:${tls.port}`;
  await api.post('/api/endpoints/approve', { url });
  const probe = await api.raw('POST', '/api/connections/probe', { url }, { 'content-type': 'application/json' });
  check(!probe.ok && tls.answered() === 0, `refuses an untrusted HTTPS certificate (${await probe.text()})`);

  kill('KILL');
  await start();
  check(await saved(), 'still has the reply after the process is killed');
  check(!/panicked/.test(logs), 'logged no panic');
} catch (e) {
  failed = true;
  console.error(e);
  console.error(`--- server log ---\n${logs}`);
} finally {
  try {
    kill('TERM');
  } catch {
    // Already gone.
  }
  for (const undo of [['forward', '--remove', `tcp:${port}`], ...reversed.map((p) => ['reverse', '--remove', `tcp:${p}`])]) {
    try {
      adb(...undo);
    } catch {
      // Never set up.
    }
  }
  try {
    shell(`rm -rf ${dir}`);
  } catch {
    // The device went away.
  }
  rmSync(local, { recursive: true, force: true });
  tls.server.close();
  await fake.close();
}
process.exit(failed ? 1 : 0);
