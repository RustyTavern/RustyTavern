#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-or-later

// Installs the Android app in an emulator and checks what a phone user relies
// on: opening it starts the server, a reply finishes with the screen off and
// the phone dozing, a killed app keeps the text it had, Stop and Start work,
// and installing an update keeps the chats. docs/android.md.
//
//   node e2e/android-app.mjs target/rustytavern-android-x86_64.apk
//
// Emulator only: it needs `adb root` to add a certificate authority, and it
// removes the test app and its data at the start and the end.

import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import net from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import tls from 'node:tls';
import { startFakeModel } from './fake-model.mjs';
import { adb, check, deviceLine, quietly, shell } from './lib/android.mjs';
import { Api } from './lib/api.ts';
import { until } from './lib/server.ts';

const APP = 'io.github.rustytavern.test';
const ACTIVITY = `${APP}/io.github.rustytavern.MainActivity`;
const APP_PORT = 8800;
/** The computer that runs the emulator, seen from inside it. */
const HOST = '10.0.2.2';
/** Software emulation is many times slower than a phone. */
const SLOW = Number(process.env.RT_ANDROID_SLOW ?? 1);

const apk = process.argv[2];
if (!apk) {
  console.error('usage: node e2e/android-app.mjs <APK built for the emulator>');
  process.exit(2);
}
if (!adb('shell', 'getprop ro.kernel.qemu; getprop ro.boot.qemu').includes('1')) {
  console.error('This check changes system settings, so it runs on an emulator only.');
  process.exit(2);
}

const local = mkdtempSync(join(tmpdir(), 'rt-android-app-'));
// adb picks and holds the port (`tcp:0`), so nothing else can take it first.
let port;
let api;

/** The fake model behind HTTPS, with a certificate from our own authority. */
async function httpsFront(target) {
  const at = (f) => join(local, f);
  const openssl = (...args) => execFileSync('openssl', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim();
  openssl('req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-keyout', at('ca.key'), '-out', at('ca.pem'), '-days', '2', '-subj', '/CN=RustyTavern test authority');
  openssl('req', '-newkey', 'rsa:2048', '-nodes', '-keyout', at('leaf.key'), '-out', at('leaf.csr'), '-subj', '/CN=model');
  writeFileSync(at('leaf.ext'), `subjectAltName=IP:${HOST}\nbasicConstraints=CA:FALSE\n`);
  openssl('x509', '-req', '-in', at('leaf.csr'), '-CA', at('ca.pem'), '-CAkey', at('ca.key'), '-CAcreateserial', '-days', '2', '-extfile', at('leaf.ext'), '-out', at('leaf.pem'));
  // Passes bytes through to one fixed port, so no request can choose where it goes.
  const { port: modelPort } = new URL(target);
  const server = tls.createServer({ key: readFileSync(at('leaf.key')), cert: readFileSync(at('leaf.pem')) }, (phone) => {
    const model = net.connect(Number(modelPort), '127.0.0.1');
    phone.on('error', () => model.destroy()).on('close', () => model.destroy());
    model.on('error', () => phone.destroy()).on('close', () => phone.end());
    phone.pipe(model).pipe(phone);
  });
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
  // Android names these files after OpenSSL's old subject hash.
  const name = `${openssl('x509', '-subject_hash_old', '-noout', '-in', at('ca.pem'))}.0`;
  return { url: `https://${HOST}:${server.address().port}`, ca: at('ca.pem'), device: `/data/misc/user/0/cacerts-added/${name}`, close: () => server.close() };
}

const open = () => shell(`am start -W -n ${ACTIVITY}`);
const answers = () => api.get('/api/health').then(() => true, () => false);
const awake = () => shell('dumpsys power').split('\n').some((l) => l.includes('WAKE_LOCK') && l.includes('RustyTavern:reply'));

/** Taps the button with this label in the app. */
async function tap(label) {
  const at = await until(
    `the ${label} button`,
    () => {
      const screen = shell('uiautomator dump /data/local/tmp/rt-ui.xml > /dev/null; cat /data/local/tmp/rt-ui.xml');
      const node = screen.split('<node').find((n) => new RegExp(`text="${label}"`, 'i').test(n) && /enabled="true"/.test(n));
      return /bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"/.exec(node ?? '');
    },
    60_000 * SLOW,
  );
  const [x1, y1, x2, y2] = at.slice(1).map(Number);
  shell(`input tap ${(x1 + x2) >> 1} ${(y1 + y2) >> 1}`);
}

/**
 * Adds the test model as a connection. Right after the app opens the phone's
 * network or its trust in our authority may not be ready, and both show as
 * `backend_unreachable`, so retry, and say which one it was if it never works.
 */
async function connectToModel() {
  const { hostname, port: modelPort } = new URL(front.url);
  await api.post('/api/endpoints/approve', { url: front.url });
  try {
    await until('the phone to reach the test model', () => api.post('/api/connections', { url: front.url }).then(() => true), 60_000 * SLOW);
  } catch (e) {
    let reachable = false;
    try {
      shell(`echo | nc -w 3 ${hostname} ${modelPort}`);
      reachable = true;
    } catch {
      // The connection itself failed.
    }
    throw new Error(
      reachable
        ? `The phone reaches ${front.url} but the app does not accept it: it does not trust the test certificate authority.`
        : `The phone cannot open a connection to ${front.url}: the emulator network is not up.`,
      { cause: e },
    );
  }
}

const fake = await startFakeModel({ kind: 'kobold' });
const front = await httpsFront(fake.url);
let failed = false;
try {
  console.log(deviceLine());
  adb('root');
  adb('wait-for-device');
  shell('mkdir -p /data/misc/user/0/cacerts-added');
  adb('push', front.ca, front.device);
  shell(`chown -R system:system /data/misc/user/0/cacerts-added; chmod 755 /data/misc/user/0/cacerts-added; chmod 644 ${front.device}; restorecon -R /data/misc/user/0/cacerts-added`);

  quietly(() => adb('uninstall', APP));
  adb('install', apk);
  shell(`pm grant ${APP} android.permission.POST_NOTIFICATIONS`);
  port = Number(adb('forward', 'tcp:0', `tcp:${APP_PORT}`));
  api = new Api(`http://127.0.0.1:${port}`);
  open();
  await until('the server to answer', answers, 60_000 * SLOW);
  check(true, 'opening the app starts the server');
  const page = await (await fetch(api.base)).text();
  check(/\/assets\/[^"']+\.js/.test(page), 'serves the web client');

  await connectToModel();
  const who = await api.post('/api/characters', { fields: { name: 'Mira' } });
  const { chat_id: chat } = await api.post('/api/chats', { character_id: who.id });
  const has = async (text) => JSON.stringify(await api.get(`/api/chats/${chat}`)).includes(text);
  const ask = async (reply, delayMs) => {
    fake.setReply(reply);
    fake.setDelay(delayMs);
    await api.post(`/api/chats/${chat}/messages`, { text: 'Knock on the door.' });
    await api.post(`/api/chats/${chat}/generate`, { kind: 'new' });
  };

  await ask('The lantern flickers twice.', 20);
  await until('the reply', () => has('flickers twice.'), 30_000 * SLOW);
  check(true, 'saves a reply over HTTPS from a certificate this phone trusts');
  await until('the wake lock to be released', () => !awake(), 30_000 * SLOW);
  check(true, 'lets the phone sleep when no reply is running');

  shell(`dumpsys deviceidle whitelist +${APP}`);
  shell('input keyevent HOME');
  const long = Array.from({ length: 60 }, (_, i) => `step${i}`).join(' ');
  await ask(long, 300 * SLOW);
  await until('the reply to begin', () => has('step1 '), 30_000 * SLOW);
  check(awake(), 'keeps the phone awake while a reply runs');
  // Some system images ship with Doze switched off.
  shell('dumpsys battery unplug; input keyevent SLEEP; dumpsys deviceidle enable');
  let doze = '';
  try {
    await until('the phone to doze', () => (doze = shell('dumpsys deviceidle force-idle; dumpsys deviceidle get deep')).endsWith('\nIDLE'), 10_000 * SLOW);
  } catch (e) {
    throw new Error(`Android did not doze: ${doze}\n${shell('dumpsys deviceidle | tail -40; dumpsys power | grep -i wakefulness')}`, { cause: e });
  }
  check(!(await has('step59')), 'the phone dozes with the reply half written');
  await until('the reply to finish while dozing', () => has('step59'), 60_000 * SLOW);
  check(shell('dumpsys deviceidle get deep') === 'IDLE', 'finishes the reply with the screen off while the phone dozes');
  shell('dumpsys deviceidle unforce; dumpsys battery reset; input keyevent WAKEUP; wm dismiss-keyguard');

  await ask(long.replaceAll('step', 'kill'), 300 * SLOW);
  await until('part of the reply', () => has('kill5'), 30_000 * SLOW);
  shell(`am force-stop ${APP}`);
  check(!(await answers()), 'the app is killed mid-reply');
  open();
  await until('the server to answer again', answers, 60_000 * SLOW);
  check((await has('kill5')) && !(await has('kill59')), 'keeps the partial reply');

  await tap('Stop');
  await until('the server to stop', async () => !(await answers()), 30_000 * SLOW);
  await until('the service to end', () => !shell(`dumpsys activity services ${APP}`).includes('ServerService'), 30_000 * SLOW);
  check(true, 'Stop ends the server and its service');
  await tap('Start');
  await until('the server to start', answers, 60_000 * SLOW);
  check(await has('step59'), 'Start brings it back');

  adb('install', '-r', apk);
  open();
  await until('the server after an update', answers, 60_000 * SLOW);
  check(await has('step59'), 'an update keeps the chats');
  check(!/panicked/.test(shell(`cat /data/data/${APP}/files/data/logs/rustytavern.log`)), 'logged no panic');
} catch (e) {
  failed = true;
  console.error(e);
  quietly(() => console.error(`--- server log ---\n${shell(`tail -40 /data/data/${APP}/files/data/logs/rustytavern.log`)}`));
  quietly(() => console.error(`--- logcat ---\n${shell('logcat -d -t 400').split('\n').filter((l) => /rustytavern|AndroidRuntime|DEBUG/i.test(l)).slice(-60).join('\n')}`));
} finally {
  quietly(() => shell('dumpsys deviceidle unforce; dumpsys battery reset'));
  quietly(() => adb('uninstall', APP));
  quietly(() => shell(`rm -f ${front.device} /data/local/tmp/rt-ui.xml`));
  if (port) quietly(() => adb('forward', '--remove', `tcp:${port}`));
  rmSync(local, { recursive: true, force: true });
  front.close();
  await fake.close();
}
process.exit(failed ? 1 : 0);
