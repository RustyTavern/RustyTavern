#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-or-later

// Remakes the README pictures in docs/images/ from scratch data and the fake
// model server: no real cards, chats or models. Needs the web client and the
// server built (`npm --prefix web run build`, `cargo build -p rt-server`),
// `npm --prefix e2e ci` and Python 3 with Pillow for the GIF.
//
//   node scripts/readme-media.mjs
//
// Writes chat-desktop.png, chat-phone.png and handoff.gif.

import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const root = join(fileURLToPath(import.meta.url), '..', '..');
const { chromium, devices } = createRequire(join(root, 'e2e', 'package.json'))('@playwright/test');
const { cardPng } = await import('../e2e/lib/seed.ts');
const { Api } = await import('../e2e/lib/api.ts');
const { cleanScratch, cli, scratch, startServer } = await import('../e2e/lib/server.ts');
const { startFakeModel } = await import('../e2e/fake-model.mjs');

const out = join(root, 'docs', 'images');
mkdirSync(out, { recursive: true });

const THEME = process.env.README_THEME ?? '';
const CHAR = 'Maren of the Lantern';
const REPLY =
  'Maren lifts the lantern higher and the light climbs the wet stone. "Mind the third step," she says. ' +
  '"It has been waiting for someone careless since the flood." She waits until you have both feet on dry ground, ' +
  'then pushes the door open with her shoulder and the cold of the cellar rolls out to meet you.';

function line(name, isUser, minute, mes) {
  return JSON.stringify({
    name,
    is_user: isUser,
    is_system: false,
    send_date: `2026-01-01T00:${String(minute).padStart(2, '0')}:00.000Z`,
    mes,
    extra: {},
  });
}

// Synthetic characters and one chat in SillyTavern's folder layout.
const st = join(scratch('readme-st'), 'default-user');
const people = [
  [CHAR, 'A ferry keeper who knows every cellar on the river.'],
  ['Captain Ilsa Vane', 'A retired airship captain with a short temper.'],
  ['Pip the Archivist', 'A cheerful clerk who loves a good index.'],
  ['Doctor Ashgrove', 'A field doctor who has seen everything twice.'],
];
mkdirSync(join(st, 'characters'), { recursive: true });
mkdirSync(join(st, 'chats', CHAR), { recursive: true });
people.forEach(([name, description], i) => {
  writeFileSync(join(st, 'characters', `${name}.png`), cardPng({ name, description, imageSeed: i + 3, size: 96, firstMessage: 'The river is quiet tonight.' }));
});
writeFileSync(
  join(st, 'chats', CHAR, 'The old mill.jsonl'),
  [
    JSON.stringify({ user_name: 'You', character_name: CHAR, chat_metadata: {} }),
    line(CHAR, false, 0, 'The ferry bumps the landing and Maren ties off the rope. "Last crossing of the night," she says. "Where to?"'),
    line('You', true, 1, 'The old mill. I was told there is something in the cellar worth seeing.'),
    line(CHAR, false, 2, 'She studies you for a moment, then takes the lantern from its hook. "Then you will want a light, and someone who knows the stairs."'),
    line('You', true, 3, 'Lead the way. I will keep close.'),
  ].join('\n') + '\n',
);

const dataDir = scratch('readme-data');
const imp = cli(dataDir, ['import-st', st]);
if (imp.status !== 0) throw new Error(`import-st failed:\n${imp.stdout}\n${imp.stderr}`);
const server = await startServer({ dataDir });
const model = await startFakeModel({ kind: 'kobold', reply: REPLY, delayMs: 140 });
const api = new Api(server.url);
await api.addConnection(model.url);

const browser = await chromium.launch();
const tmp = mkdtempSync(join(tmpdir(), 'rt-readme-'));
const desktopOpts = { viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1, colorScheme: 'dark' };
const phoneOpts = { ...devices['iPhone 13'], defaultBrowserType: undefined, colorScheme: 'dark' };

async function theme(page) {
  if (THEME) await page.addInitScript((t) => localStorage.setItem('rt.theme', t), THEME);
}
async function openChat(page) {
  await page.goto(server.url);
  await page.locator('.list .row').filter({ hasText: CHAR }).click();
  await page.getByRole('textbox', { name: 'Message' }).waitFor();
}

try {
  // Still pictures of the finished chat.
  const d = await browser.newContext({ ...desktopOpts, deviceScaleFactor: 2 });
  await theme(await d.newPage());
  const dp = await d.newPage();
  await theme(dp);
  await openChat(dp);
  await dp.waitForTimeout(600);
  await dp.screenshot({ path: join(out, 'chat-desktop.png') });
  await d.close();

  const p = await browser.newContext(phoneOpts);
  const pp = await p.newPage();
  await theme(pp);
  await openChat(pp);
  await pp.waitForTimeout(600);
  await pp.screenshot({ path: join(out, 'chat-phone.png') });
  await p.close();

  // Handoff: send on the desktop, close it mid reply, open the chat on a phone.
  const frames = [];
  let n = 0;
  const shot = async (page, kind) => {
    const path = join(tmp, `${String(n++).padStart(3, '0')}-${kind}.png`);
    await page.screenshot({ path });
    frames.push(path);
  };
  const d2 = await browser.newContext(desktopOpts);
  const dpg = await d2.newPage();
  await theme(dpg);
  await openChat(dpg);
  await shot(dpg, 'desktop');
  const box = dpg.getByRole('textbox', { name: 'Message' });
  await box.fill('Down the stairs, then. What is that sound?');
  await box.press('Enter');
  for (let i = 0; i < 6; i++) {
    await dpg.waitForTimeout(450);
    await shot(dpg, 'desktop');
  }
  await d2.close(); // the tab goes away mid reply; the server keeps going
  await new Promise((r) => setTimeout(r, 2500));
  const p2 = await browser.newContext(phoneOpts);
  const ppg = await p2.newPage();
  await theme(ppg);
  await openChat(ppg);
  await ppg.getByText('cellar rolls out to meet you.').waitFor({ timeout: 20_000 });
  await ppg.waitForTimeout(400);
  for (let i = 0; i < 3; i++) await shot(ppg, 'phone');
  await p2.close();

  const gif = spawnSync('python3', ['-I', join(root, 'scripts', 'readme-gif.py'), join(out, 'handoff.gif'), ...frames], { stdio: 'inherit' });
  if (gif.status !== 0) throw new Error('readme-gif.py failed');
} finally {
  await browser.close();
  await model.close();
  await server.stop();
  cleanScratch();
  rmSync(tmp, { recursive: true, force: true });
}
