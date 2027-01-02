// SPDX-License-Identifier: AGPL-3.0-or-later

// The extension catalog, installing from an address, and updates (EXT-06),
// against a site on this machine.

import { createHash } from 'node:crypto';
import { type Server as HttpServer, createServer } from 'node:http';
import { readFileSync } from 'node:fs';
import type { AddressInfo } from 'node:net';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { type TestExtension, clockDir, extension, find, uninstall } from '../lib/extensions.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { indexRow, openSettings } from '../lib/settings.ts';

let env: Env;
let site: HttpServer;
let origin: string;
const files = new Map<string, string | Buffer>();
const sha256 = (data: string | Buffer) => createHash('sha256').update(data).digest('hex');

/** Puts these extensions in the catalog, each with its files. */
function list(...all: TestExtension[]) {
  const extensions = all.map((e) => {
    files.set(`/${e.manifest.id}.js`, e.code);
    const log = files.get('/CHANGELOG.md');
    const notes = log === undefined ? {} : { changelog: 'CHANGELOG.md', changelog_sha256: sha256(log) };
    const entry = { manifest: e.manifest, module: `${e.manifest.id}.js`, sha256: sha256(e.code), ...notes };
    if (!e.server) return entry;
    const wasm = Buffer.from(e.server, 'base64');
    files.set(`/${e.manifest.id}.wasm`, wasm);
    return { ...entry, server: `${e.manifest.id}.wasm`, server_sha256: sha256(wasm) };
  });
  files.set('/index.json', JSON.stringify({ format: 1, extensions }));
}

const notes = (version: string, permissions: string[]) =>
  extension('notes', `export default (rt) => rt.ui.panel({ id: 'p', title: 'Notes' }).render([{ type: 'text', text: '${version}' }]);`, {
    name: 'Notes',
    version,
    author: 'Ada',
    permissions,
  });

test.beforeAll(async () => {
  site = createServer((req, res) => {
    const file = files.get(req.url ?? '');
    res.writeHead(file === undefined ? 404 : 200).end(file);
  });
  await new Promise<void>((ok) => site.listen(0, '127.0.0.1', ok));
  origin = `http://127.0.0.1:${(site.address() as AddressInfo).port}`;
  env = await seededServer('catalog', { cards: 1, chats: 1, quickReplies: false }, { env: { RT_EXTENSION_CATALOG: `${origin}/index.json` } });
});

test.afterEach(async () => {
  for (const e of await env.api.get<any[]>('/api/extensions')) await uninstall(env.api, e.id);
  files.clear();
});

test.afterAll(async () => {
  await env?.server.stop();
  site?.close();
  cleanScratch();
});

/** `waiting`: what Settings says about updates on the way there. */
async function openExtensions(page: Page, waiting?: string) {
  await page.goto('about:blank');
  await page.goto(env.server.url);
  await openSettings(page);
  if (waiting) await expect(indexRow(page, 'Extensions')).toContainText(waiting);
  await indexRow(page, 'Extensions').click();
  await expect(page.getByRole('heading', { name: 'Extensions', level: 1 })).toBeVisible();
}

const card = (page: Page, name: string) => page.getByRole('article', { name });

test('browse, install, and an update that needs more', { tag: '@phone' }, async ({ page }) => {
  const later = extension('later', 'export default 1;', { name: 'Later', sdk: '^9' });
  const deep = extension('deep', 'export default 1;', { name: 'Deep', kind: 'trusted' });
  list(notes('1.0.0', ['ui:panel']), later, deep);
  await openExtensions(page);
  await page.getByRole('button', { name: 'Browse the catalog…' }).click();
  const catalog = page.getByRole('region', { name: 'Catalog' });
  const entry = catalog.getByRole('listitem').filter({ has: page.getByRole('heading', { name: 'Notes' }) });
  await expect(entry).toContainText('Version 1.0.0 by Ada');
  await expect(entry).toContainText('Contacts other servers: no');
  await expect(entry).toContainText('Can cost money: no');
  await expect(entry).toContainText('Changes chats: no');
  await expect(entry).toContainText('Add panels, opened from the chat menu');
  await expect(catalog.getByRole('listitem').filter({ has: page.getByRole('heading', { name: 'Deep' }) })).toContainText('Contacts other servers: it could');
  await expect(catalog).toContainText('Later cannot be installed here:');

  await entry.getByRole('button', { name: 'Look at Notes' }).click();
  await page.getByRole('dialog', { name: 'Install Notes?' }).getByRole('button', { name: 'Install' }).click();
  await page.getByRole('dialog', { name: 'Turn on Notes?' }).getByRole('button', { name: 'Turn on' }).click();
  await expect(card(page, 'Notes').getByText('Running')).toBeVisible();
  await expect(card(page, 'Notes')).toContainText('From the catalog');
  await page.getByRole('button', { name: 'Check for updates' }).click();
  await expect(page.getByText('No updates found')).toBeVisible();

  files.set('/CHANGELOG.md', '## 1.1.0\n- Edits <b>messages</b>.\n\n## 1.0.0\n- First version.\n');
  list(notes('1.1.0', ['ui:panel', 'chat:write']));
  await page.getByRole('button', { name: 'Check for updates' }).click();
  await expect(card(page, 'Notes')).toContainText('Version 1.1.0 is available. It asks for more access.');
  // Found, not installed: the old version goes on.
  expect(await find(env.api, 'notes')).toMatchObject({ version: '1.0.0', allowed: true });

  await openExtensions(page, '1 update available');
  await card(page, 'Notes').getByRole('button', { name: 'Look at the update of Notes' }).click();
  const offer = page.getByRole('dialog', { name: 'Update Notes to 1.1.0?' });
  await expect(offer.getByTestId('offer-adds')).toContainText('Add messages to the chat you have open and change them');
  await expect(offer).toContainText('Changes chats: yes');
  await expect(offer.getByRole('heading', { name: 'What changed' })).toBeVisible();
  // Plain text, and only what is newer than the installed version.
  await expect(offer).toContainText('- Edits <b>messages</b>.');
  await expect(offer).not.toContainText('First version.');
  await offer.getByRole('button', { name: 'Update' }).click();
  const consent = page.getByRole('dialog', { name: 'Turn on Notes?' });
  await consent.getByRole('button', { name: 'Cancel' }).click();
  await expect(card(page, 'Notes')).toContainText('Off until you agree to what this version needs.');
  await card(page, 'Notes').getByRole('button', { name: 'Review…' }).click();
  await consent.getByRole('button', { name: 'Turn on' }).click();
  await expect(card(page, 'Notes').getByText('Running')).toBeVisible();
  expect(await find(env.api, 'notes')).toMatchObject({ version: '1.1.0', allowed: true });
});

test('a file that is not the reviewed one is not installed', async ({ page }) => {
  list(notes('1.0.0', []));
  files.set('/notes.js', 'export default "other";');
  await openExtensions(page);
  await page.getByRole('button', { name: 'Browse the catalog…' }).click();
  await page.getByRole('button', { name: 'Refresh' }).click();
  // The version the test before this one listed can be looked at until the
  // refresh is done.
  await expect(page.getByRole('region', { name: 'Catalog' })).toContainText('Version 1.0.0 by Ada');
  await page.getByRole('button', { name: 'Look at Notes' }).click();
  const offer = page.getByRole('dialog', { name: 'Install Notes?' });
  await offer.getByRole('button', { name: 'Install' }).click();
  await expect(offer.getByRole('alert')).toContainText('is not the one that was reviewed for the catalog');
  expect(await find(env.api, 'notes')).toBeUndefined();
});

test('install from an address, after allowing it', { tag: '@phone' }, async ({ page }) => {
  const e = notes('1.0.0', ['generate']);
  files.set('/mine/manifest.json', JSON.stringify(e.manifest));
  files.set('/mine/main.js', e.code);
  await openExtensions(page);
  const address = page.getByRole('textbox', { name: 'Address of an extension' });
  await address.fill(`${origin}/nothing/`);
  await address.press('Enter');
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: `Allow ${origin}` }).click();
  await expect(dialog.getByRole('alert')).toContainText('the file is not there');
  await dialog.getByRole('button', { name: 'Cancel' }).click();

  await address.fill(`${origin}/mine/`);
  await address.press('Enter');
  await expect(dialog).toContainText('Can cost money: yes');
  await expect(dialog).not.toContainText('What changed');
  // It changes while the admin reads.
  files.set('/mine/main.js', `${e.code}\n`);
  await dialog.getByRole('button', { name: 'Install' }).click();
  await expect(dialog.getByRole('alert')).toContainText('changed while you were reading');
  await dialog.getByRole('button', { name: 'Install' }).click();
  await page.getByRole('dialog', { name: 'Turn on Notes?' }).getByRole('button', { name: 'Cancel' }).click();
  await expect(card(page, 'Notes')).toContainText(`From ${origin}/mine/manifest.json`);

  // An update without a changelog says so and still installs.
  files.set('/mine/manifest.json', JSON.stringify(notes('1.1.0', ['generate']).manifest));
  await page.getByRole('button', { name: 'Check for updates' }).click();
  await card(page, 'Notes').getByRole('button', { name: 'Look at the update of Notes' }).click();
  const update = page.getByRole('dialog', { name: 'Update Notes to 1.1.0?' });
  await expect(update).toContainText('No notes for this update.');
  await update.getByRole('button', { name: 'Update' }).click();
  // Not the card: it names 1.1.0 while the update is only on offer (#987).
  await expect.poll(async () => (await find(env.api, 'notes'))?.version).toBe('1.1.0');
});

test('one with a server part, from the catalog and from an address', { tag: '@phone' }, async ({ page }) => {
  const read = (name: string) => readFileSync(join(clockDir, name));
  const clock: TestExtension = { manifest: JSON.parse(String(read('manifest.json'))), code: String(read('main.js')), server: read('server.wasm').toString('base64') };
  list(clock);
  // Anything but the reviewed file stops the whole install.
  files.set('/story-clock.wasm', 'other');
  await openExtensions(page);
  await page.getByRole('button', { name: 'Browse the catalog…' }).click();
  await page.getByRole('button', { name: 'Refresh' }).click();
  await page.getByRole('button', { name: 'Look at Story clock' }).click();
  const offer = page.getByRole('dialog', { name: 'Install Story clock?' });
  await expect(offer).toContainText('Run on the server, also when the app is closed');
  await offer.getByRole('button', { name: 'Install' }).click();
  await expect(offer.getByRole('alert')).toContainText('is not the one that was reviewed for the catalog');
  expect(await find(env.api, 'story-clock')).toBeUndefined();

  files.set('/story-clock.wasm', read('server.wasm'));
  await offer.getByRole('button', { name: 'Install' }).click();
  const consent = page.getByRole('dialog', { name: 'Turn on Story clock?' });
  await consent.getByRole('button', { name: 'Turn on' }).click();
  await expect(card(page, 'Story clock').getByText('Runs on the server, also when the app is closed')).toBeVisible();
  await expect(card(page, 'Story clock')).toContainText('From the catalog');
  expect(await find(env.api, 'story-clock')).toMatchObject({ server: true, allowed: true });
  await uninstall(env.api, 'story-clock');

  for (const name of ['manifest.json', 'main.js', 'server.wasm']) files.set(`/clock/${name}`, read(name));
  await openExtensions(page);
  const address = page.getByRole('textbox', { name: 'Address of an extension' });
  await address.fill(`${origin}/clock/`);
  await address.press('Enter');
  // The test before this one may have allowed the site already.
  const allow = offer.or(page.getByRole('button', { name: `Allow ${origin}` }));
  await expect(allow.first()).toBeVisible();
  if (!(await offer.isVisible())) await page.getByRole('button', { name: `Allow ${origin}` }).click();
  await offer.getByRole('button', { name: 'Install' }).click();
  await consent.getByRole('button', { name: 'Cancel' }).click();
  await expect(card(page, 'Story clock')).toContainText(`From ${origin}/clock/manifest.json`);
  expect(await find(env.api, 'story-clock')).toMatchObject({ server: true, enabled: false });
});

/** Lists the Story clock with work that runs every so many minutes. Only that differs. */
function listClock(every_minutes: number) {
  const read = (name: string) => readFileSync(join(clockDir, name));
  const manifest = JSON.parse(String(read('manifest.json')));
  manifest.server.every_minutes = every_minutes;
  manifest.permissions.push('hook:schedule');
  list({ manifest, code: String(read('main.js')), server: read('server.wasm').toString('base64') });
}

/** The server fetches the catalog again, and answers what it offers. */
const freshOffer = async () => (await env.api.get<any>('/api/extension-catalog?fresh=true')).offers[0];

async function lookAtClock(page: Page) {
  await openExtensions(page);
  await page.getByRole('button', { name: 'Browse the catalog…' }).click();
  await page.getByRole('button', { name: 'Look at Story clock' }).click();
}

scenario('the install dialog says how often an extension runs by itself', { tag: '@phone' }, async ({ page }) => {
  await Given('a catalog extension that runs every 24 hours', async () => {
    listClock(1440);
    await freshOffer();
  });
  await When('an admin looks at it', () => lookAtClock(page));
  await Then('the dialog says that it runs by itself every 24 hours', () =>
    expect(page.getByRole('dialog', { name: 'Install Story clock?' })).toContainText('Runs by itself every 24 hours.'),
  );
});

scenario('an update that only changes the interval is reported and says so', { tag: '@phone' }, async ({ page }) => {
  await Given('an installed extension that runs every 24 hours', async () => {
    listClock(1440);
    const { pin } = await freshOffer();
    await env.api.post('/api/extension-offers/install', { from: { catalog: 'story-clock' }, pin, base_rev: 0 });
  });
  await And('a catalog with the same version and files that runs every 5 minutes', () => listClock(5));
  await When('the admin checks for updates', async () => {
    await openExtensions(page);
    await page.getByRole('button', { name: 'Check for updates' }).click();
  });
  const dialog = page.getByRole('dialog', { name: /Story clock/ });
  await Then('an update is reported', () => expect(card(page, 'Story clock')).toContainText('Version 1.0.0 is available.'));
  await And('its dialog says every 5 minutes', async () => {
    await card(page, 'Story clock').getByRole('button', { name: 'Look at the update of Story clock' }).click();
    await expect(dialog).toContainText('Runs by itself every 5 minutes.');
  });
  await And('once it is installed the next check finds nothing', async () => {
    await dialog.getByRole('button', { name: 'Replace' }).click();
    await expect.poll(async () => (await find(env.api, 'story-clock')).every_minutes).toBe(5);
    await page.getByRole('dialog', { name: 'Turn on Story clock?' }).getByRole('button', { name: 'Cancel' }).click();
    await page.getByRole('button', { name: 'Check for updates' }).click();
    await expect(page.getByText('No updates found')).toBeVisible();
  });
});

scenario('an interval that changes while the dialog is open is shown before installing', async ({ page }) => {
  const dialog = page.getByRole('dialog', { name: 'Install Story clock?' });
  await Given('a dialog for an extension that runs every 24 hours', async () => {
    listClock(1440);
    await freshOffer();
    await lookAtClock(page);
    await expect(dialog).toBeVisible();
  });
  await And('a source that now has every 5 minutes', async () => {
    listClock(5);
    await freshOffer();
  });
  await When('the admin presses Install', () => dialog.getByRole('button', { name: 'Install' }).click());
  await Then('the dialog says that it changed, and every 5 minutes', async () => {
    await expect(dialog.getByRole('alert')).toContainText('changed while you were reading');
    await expect(dialog).toContainText('Runs by itself every 5 minutes.');
  });
  await And('nothing is installed', async () => expect(await find(env.api, 'story-clock')).toBeUndefined());
});
