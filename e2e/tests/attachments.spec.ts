// SPDX-License-Identifier: AGPL-3.0-or-later

// Image attachments (MED-01, #114): attach by file picker, paste and drop,
// thumbnails in the chat, the image sent to a vision model, and the note
// when the model cannot see images.

import { expect, type Page, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { cardPng } from '../lib/seed.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

let env: Env;
let blind: FakeModel;
let seeing: FakeModel;

const png = (seed: number) => cardPng({ name: `Pic ${seed}`, imageSeed: seed, size: 32 });

test.beforeAll(async () => {
  env = await seededServer('attachments', { cards: 2, chats: 2, quickReplies: false });
  blind = await startFakeModel({ kind: 'kobold', reply: 'I only read text.', delayMs: 5 });
  seeing = await startFakeModel({ kind: 'openai', reply: 'A small square of noise.', delayMs: 5, vision: true });
});

test.afterAll(async () => {
  await env?.server.stop();
  await blind?.close();
  await seeing?.close();
  cleanScratch();
});

async function openChat(page: Page, name: string) {
  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: name }).click();
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
}

test('a model without vision: the image stays in the chat and the box says so', async ({ page }) => {
  await env.api.addConnection(blind.url);
  await openChat(page, 'Seed 000');
  await page.locator('input[type=file]').setInputFiles({ name: 'one.png', mimeType: 'image/png', buffer: png(1) });
  const strip = page.locator('.attached');
  await expect(strip.locator('img')).toHaveCount(1);
  await expect(strip).toContainText('cannot see images');

  // Something that is not an image is refused with a reason.
  await page.locator('input[type=file]').setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('hi') });
  await expect(strip.getByRole('alert')).toContainText('notes.txt is not a PNG, JPEG, GIF or WebP image.');

  await page.getByRole('textbox', { name: 'Message' }).fill('Can you see it?');
  await page.getByRole('button', { name: 'Send' }).click();
  await expect(page.getByText('I only read text.', { exact: true })).toBeVisible();
  await expect(page.locator('.images img')).toHaveCount(1);
  expect(blind.requests.length).toBe(1);
  expect(blind.requests[0].images).toBeUndefined();
  expect(String(blind.requests[0].prompt)).not.toContain('Attached Image');
});

test('a vision model gets images attached by picker, paste and drop', async ({ page }) => {
  const conn = await env.api.addConnection(`${seeing.url}/v1`, { kind: 'openai_chat' });
  expect(conn.caps.vision).toBe(true);
  await env.api.setUserSetting('connection', conn.id);
  await openChat(page, 'Seed 001');

  await page.locator('input[type=file]').setInputFiles({ name: 'a.png', mimeType: 'image/png', buffer: png(2) });
  const strip = page.locator('.attached');
  await expect(strip.locator('img')).toHaveCount(1);

  // Paste an image into the message box.
  const b64 = png(3).toString('base64');
  await page.getByRole('textbox', { name: 'Message' }).evaluate((el, data) => {
    const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
    const dt = new DataTransfer();
    dt.items.add(new File([bytes], 'pasted.png', { type: 'image/png' }));
    el.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }));
  }, b64);
  await expect(strip.locator('img')).toHaveCount(2);

  // Drop one on the chat.
  const drop = await page.evaluateHandle((data) => {
    const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
    const dt = new DataTransfer();
    dt.items.add(new File([bytes], 'dropped.png', { type: 'image/png' }));
    return dt;
  }, png(4).toString('base64'));
  await page.locator('.chat').dispatchEvent('dragover', { dataTransfer: drop });
  await expect(page.getByText('Drop images to attach them')).toBeVisible();
  await page.locator('.chat').dispatchEvent('drop', { dataTransfer: drop });
  await expect(strip.locator('img')).toHaveCount(3);
  await expect(strip).not.toContainText('cannot see images');

  // Remove one before sending.
  await strip.getByRole('button', { name: 'Remove image 3' }).click();
  await expect(strip.locator('img')).toHaveCount(2);

  await page.getByRole('textbox', { name: 'Message' }).fill('What are these?');
  await page.getByRole('button', { name: 'Send' }).click();
  await expect(page.getByText('A small square of noise.', { exact: true })).toBeVisible();
  await expect(page.locator('.attached')).toHaveCount(0);

  // The request carried both images as data URLs in the user's turn.
  expect(seeing.requests.length).toBe(1);
  const turns = seeing.requests[0].messages as any[];
  const parts = turns.flatMap((m) => (Array.isArray(m.content) ? m.content : []));
  const urls = parts.filter((p) => p.type === 'image_url').map((p) => p.image_url.url);
  expect(urls).toHaveLength(2);
  for (const u of urls) expect(u).toMatch(/^data:image\/png;base64,/);
  expect(parts.some((p) => p.type === 'text' && String(p.text).includes('What are these?'))).toBe(true);

  // Thumbnails in the chat; the original only when opened. They survive a reload.
  await page.reload();
  const thumbs = page.locator('.images img');
  await expect(thumbs).toHaveCount(2);
  await expect(thumbs.first()).toHaveAttribute('src', /\/api\/images\/[0-9a-f]{64}\/medium$/);
  await page.getByRole('button', { name: 'Open image 1' }).click();
  await expect(page.locator('.backdrop img')).toHaveAttribute('src', /\/api\/images\/[0-9a-f]{64}$/);
  await page.keyboard.press('Escape');

  // A regenerated reply still sends the images.
  const chats = await env.api.get<any[]>('/api/chats');
  const chat = chats.find((c) => c.members.includes('Seed 001'));
  await env.api.post(`/api/chats/${chat.id}/generate`, { kind: 'swipe' });
  await expect.poll(() => seeing.requests.length).toBe(2);
  expect(JSON.stringify(seeing.requests[1].messages)).toContain('data:image/png;base64,');
});
