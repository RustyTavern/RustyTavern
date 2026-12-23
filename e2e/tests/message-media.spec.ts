// SPDX-License-Identifier: AGPL-3.0-or-later

// Issues #723 and #724: images and videos linked in a greeting or a message
// show once their site is allowed, and load through the server only.

import { createServer, type Server as HttpServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { expect, type Page, test } from '@playwright/test';
import { opId } from '../lib/api.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cardPng } from '../lib/seed.ts';
import { cleanScratch } from '../lib/server.ts';

/** Two seconds of one color, made with ffmpeg. */
const VIDEO = Buffer.from(
  'GkXfo59ChoEBQveBAULygQRC84EIQoKEd2VibUKHgQJChYECGFOAZwEAAAAAAAL+EU2bdLpNu4tTq4QVSalmU6yBoU27i1OrhBZUrmtTrIHYTbuMU6uEElTDZ1OsggEeTbuMU6uEHFO7a1OsggLo7AEAAAAAAABZAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAVSalmsirXsYMPQkBNgI1MYXZmNjAuMTYuMTAwV0GNTGF2ZjYwLjE2LjEwMESJiECfQAAAAAAAFlSua8GuAQAAAAAAADjXgQFzxYgw2hpDgFtQl5yBACK1nIN1bmSIgQCGhVZfVlA4g4EBI+ODhAvrwgDgibCBoLqBWpqBAhJUw2f8c3OgY8CAZ8iaRaOHRU5DT0RFUkSHjUxhdmY2MC4xNi4xMDBzc9ZjwItjxYgw2hpDgFtQl2fIoUWjh0VOQ09ERVJEh5RMYXZjNjAuMzEuMTAyIGxpYnZweGfIoUWjiERVUkFUSU9ORIeTMDA6MDA6MDIuMDAwMDAwMDAwAB9DtnVBQ+eBAKPVgQAAgPAFAJ0BKqAAWgAARwiFhYiFhIgCAgJ1qgP4AgaaFqTnr0ZeI569GXiOevRl4jnr0ZeI569GXiOUAP77aJf/PTNeYP8nP/25H+3I/25H/7bCAKOYgQDIABECAAEQEAAYABhYL/QACICBAAAAo5iBAZAAEQIAARAQABgAGFgv9AAIgIEAAACjmIECWAARAgABEBAAGAAYWC/0AAiAgQAAAKOYgQMgABECAAEQEAAYABhYL/QACICBAAAAo5iBA+gAEQIAARAQABgAGFgv9AAIgIEAAACjmIEEsAARAgABEBAAGAAYWC/0AAiAgQAAAKOXgQV4APEBAAEQEBRgAGFgv9AAIgIEAACjmIEGQAARAgABEBAAGAAYWC/0AAiAgQAAAKOYgQcIABECAAEQEAAYABhYL/QACICBAAAAHFO7a5G7j7OBALeK94EB8YIBn/CBAw==',
  'base64',
);
const PICTURE = cardPng({ name: 'picture', size: 64 });

let env: Env;
let files: HttpServer;
let site: string;
let asked: string[] = [];

test.beforeAll(async () => {
  files = createServer((req, res) => {
    asked.push(req.url!);
    const body = { '/a.png': PICTURE, '/b.png': PICTURE, '/a.webm': VIDEO }[req.url!];
    res.writeHead(body ? 200 : 404).end(body);
  });
  await new Promise<void>((done) => files.listen(0, '127.0.0.1', done));
  site = `http://127.0.0.1:${(files.address() as AddressInfo).port}`;
  env = await seededServer('message-media', { cards: 0, chats: 0, quickReplies: false });
  // Only addresses on this machine or the local network need this one.
  await env.api.post('/api/endpoints/approve', { url: site });
  const firstMessage = [
    `Welcome. ![A tavern](${site}/a.png)`,
    `<video controls>\n<source src="${site}/a.webm" type="video/webm">\n</video>`,
    `![Lost](${site}/lost.png)`,
  ].join('\n\n');
  await env.api.call('POST', `/api/characters/import?filename=Ann.png&op_id=${opId()}`, cardPng({ name: 'Ann', firstMessage }));
  const ann = (await env.api.get<any>('/api/characters')).characters[0].id;
  await env.api.post('/api/chats', { character_id: ann, title: 'Pictures' });
});

test.afterAll(async () => {
  await env?.server.stop();
  files?.close();
  cleanScratch();
});

async function openChat(page: Page) {
  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: 'Pictures' }).click();
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
}

const width = (page: Page, name: string) =>
  page.getByRole('img', { name }).evaluate((i) => (i as HTMLImageElement).naturalWidth);

test('images and videos show once their site is allowed, on every device', async ({ page, browser }) => {
  const direct: string[] = [];
  page.on('request', (r) => {
    if (r.url().startsWith(site)) direct.push(r.url());
  });
  const ctx = await browser.newContext();
  const other = await ctx.newPage();
  await openChat(page);
  await openChat(other);
  const greeting = page.locator('article.msg').first();
  const ask = greeting.getByRole('button', { name: /^Show images and videos from/ });
  await expect(ask).toHaveCount(3);
  expect(asked).toEqual([]);
  if (process.env.SHOT) await page.screenshot({ path: `${process.env.SHOT}-ask.png` });

  await ask.first().click();
  await expect(ask).toHaveCount(0);
  await expect.poll(() => width(page, 'A tavern')).toBe(64);
  await expect.poll(() => width(other, 'A tavern')).toBe(64);
  // It plays, and can be moved to a later point.
  const video = greeting.locator('video');
  await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.duration)).toBeGreaterThan(1);
  await video.evaluate((v: HTMLVideoElement) => {
    v.currentTime = 1;
  });
  await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.seeking || v.currentTime !== 1)).toBe(false);
  // What cannot be loaded says so and links to it.
  await expect(greeting.getByRole('link', { name: /^Could not load this from/ })).toHaveAttribute('href', `${site}/lost.png`);

  // An ordinary message, from a site that is allowed by now.
  const box = page.getByRole('textbox', { name: 'Message' });
  await box.fill(`<img src="${site}/b.png" alt="Second" onerror="document.title='run'">`);
  await box.press('ControlOrMeta+Enter');
  await expect.poll(() => width(page, 'Second')).toBe(64);

  expect(direct, 'the page never contacts the site').toEqual([]);
  expect(asked.filter((u) => u === '/a.png'), 'downloaded once for both devices').toHaveLength(1);
  if (process.env.SHOT) await page.screenshot({ path: `${process.env.SHOT}-shown.png` });
  await ctx.close();
});

test('a site can be taken back in Settings', async ({ page }) => {
  await openChat(page);
  await expect(page.getByRole('img', { name: 'A tavern' })).toBeVisible();
  const other = await page.context().newPage();
  await other.goto(env.server.url);
  await other.getByRole('button', { name: 'Settings', exact: true }).click();
  await other.getByRole('button', { name: 'Approved addresses…' }).click();
  const row = other.getByRole('listitem').filter({ hasText: site }).last();
  await row.getByRole('button', { name: 'Remove' }).click();
  await expect(page.getByRole('img', { name: 'A tavern' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: /^Show images and videos from/ }).first()).toBeVisible();
});
