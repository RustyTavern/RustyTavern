// SPDX-License-Identifier: AGPL-3.0-or-later

// Runbook part D: the image archive, from the admin page. An old card
// image moves into the archive, disk use drops, history and previews stay,
// and putting it back restores the exact file.

import { createHash } from 'node:crypto';
import { expect, test } from '@playwright/test';
import { opId } from '../lib/api.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cardPng } from '../lib/seed.ts';
import { cleanScratch } from '../lib/server.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
let characterId: number;
let oldImage: string;
let oldBytesHash: string;
let imagesBefore: number;

const storage = () => env.api.get<any>('/api/admin/storage');

async function imageHash(hash: string): Promise<string> {
  const res = await env.api.raw('GET', `/api/images/${hash}`);
  expect(res.status).toBe(200);
  return createHash('sha256').update(Buffer.from(await res.arrayBuffer())).digest('hex');
}

test.beforeAll(async () => {
  env = await seededServer('archive', { cards: 0, chats: 0, quickReplies: false });
  // A large, very compressible picture, then a new one over it: the first
  // is now an old version's image that nothing current uses.
  const card = cardPng({ name: 'Archie', size: 256, flat: true, imageSeed: 3 });
  const imported = await env.api.call('POST', `/api/characters/import?op_id=${opId()}`, new Uint8Array(card));
  characterId = imported.id;
  const before = await env.api.get<any>(`/api/characters/${characterId}`);
  oldImage = before.image;
  oldBytesHash = await imageHash(oldImage);
  const next = cardPng({ name: 'x', size: 256, flat: true, imageSeed: 7 });
  await env.api.call('POST', `/api/characters/${characterId}/image?op_id=${opId()}&base_rev=${before.rev}`, new Uint8Array(next));
  imagesBefore = (await storage()).images.bytes;
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

async function openArchive(page: import('@playwright/test').Page) {
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await page.getByRole('button', { name: 'Server administration…' }).click();
  await expect(page.getByRole('heading', { name: 'Image archive' })).toBeVisible();
  await page.getByRole('spinbutton', { name: 'Days since replaced' }).fill('0');
  await page.getByRole('spinbutton', { name: 'Smallest size in KB' }).fill('0');
}

test('archiving from the admin page lowers disk use by about the reported size', async ({ page }) => {
  await openArchive(page);
  await expect(page.getByText(/1 image .* can be archived/)).toBeVisible();
  await page.getByRole('button', { name: /^Archive 1 image/ }).click();
  await page.getByRole('alertdialog', { name: 'Confirm' }).getByRole('button', { name: 'Archive' }).click();
  await expect(page.getByText(/In the archive: 1 image/)).toBeVisible();

  const s = await storage();
  const archive = await env.api.get<any>('/api/archive');
  expect(archive.archived.images).toBe(1);
  // The original left the image store, and its compressed copy is small.
  expect(imagesBefore - s.images.bytes).toBe(archive.archived.bytes);
  expect(archive.archived.archived_bytes).toBeLessThan(archive.archived.bytes / 10);
});

test('history keeps every version and the archived image still opens, byte for byte', async () => {
  const c = await env.api.get<any>(`/api/characters/${characterId}`);
  expect(c.versions.map((v: any) => v.image)).toContain(oldImage);
  expect(c.versions.length).toBeGreaterThanOrEqual(2);
  expect(await imageHash(oldImage)).toBe(oldBytesHash);
  const thumb = await env.api.raw('GET', `/api/images/${oldImage}/small`);
  expect(thumb.status).toBe(200);
});

test('putting archived images back restores them with nothing damaged', async ({ page }) => {
  await openArchive(page);
  await page.getByRole('button', { name: /^Put back archived images/ }).click();
  const restored = page.waitForResponse((r) => r.url().endsWith('/api/archive/restore'));
  await page.getByRole('alertdialog', { name: 'Confirm' }).getByRole('button', { name: 'Put back' }).click();
  expect(await (await restored).json()).toEqual({ images: 1, damaged: [] });
  await expect(page.getByText(/In the archive: 0 images/)).toBeVisible();
  // Back to where it was, plus the thumbnail made for the check above.
  const after = (await storage()).images.bytes;
  expect(after).toBeGreaterThanOrEqual(imagesBefore);
  expect(after - imagesBefore).toBeLessThan(20_000);
  expect(await imageHash(oldImage)).toBe(oldBytesHash);
});
