// SPDX-License-Identifier: AGPL-3.0-or-later

// Dialogue colors (UI-05): each character's spoken lines in the color of
// their picture or one set in the editor, the same while streaming and once
// posted, in a group, and readable on the dark and light themes.

import { expect, test, type Page } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { opId } from '../lib/api.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

test.describe.configure({ mode: 'serial' });

const THEME_DARK = 'rgb(224, 175, 104)';
const BG = { dark: 'rgb(21, 23, 29)', light: 'rgb(247, 248, 250)' };
const NAMES = ['Seed 000', 'Seed 001'] as const;

let env: Env;
let model: FakeModel;
let ids: number[];

/** Gives a character a picture of one color. */
async function paint(page: Page, id: number, color: string) {
  const url = await page.evaluate((c) => {
    const canvas = document.createElement('canvas');
    canvas.width = canvas.height = 64;
    const ctx = canvas.getContext('2d')!;
    ctx.fillStyle = c;
    ctx.fillRect(0, 0, 64, 64);
    return canvas.toDataURL('image/png');
  }, color);
  const { rev } = await env.api.get(`/api/characters/${id}`);
  const r = await env.api.raw('POST', `/api/characters/${id}/image?op_id=${opId()}&base_rev=${rev}`, new Uint8Array(Buffer.from(url.split(',')[1]!, 'base64')));
  expect(r.status, await r.text()).toBe(200);
}

test.beforeAll(async ({ browser }) => {
  env = await seededServer('dialogue-colors', { cards: 2, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: '"Stay close to me," she says, and "do not look back" follows after a while.', delayMs: 150 });
  await env.api.addConnection(model.url, { name: 'fake' });
  const { characters } = await env.api.get('/api/characters');
  ids = NAMES.map((n) => characters.find((c: any) => c.name === n).id);
  const page = await browser.newPage();
  await paint(page, ids[0]!, '#802040');
  await paint(page, ids[1]!, '#205080');
  await page.close();
  await env.api.post('/api/chats/group', { character_ids: ids });
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

const pane = (page: Page) => page.locator('.pane:not(.hidden)');
const speech = (page: Page, name: string) => pane(page).locator('article.msg', { has: page.getByRole('button', { name, exact: true }) }).locator('q.dq');
/** Never empty: an element replaced while it was read is read again. */
async function colorOf(page: Page, name: string): Promise<string> {
  let color = '';
  await expect.poll(async () => (color = await speech(page, name).last().evaluate((el) => getComputedStyle(el).color))).not.toBe('');
  return color;
}

const rgb = (css: string) => css.match(/\d+/g)!.slice(0, 3).map(Number) as [number, number, number];
function contrast(a: string, b: string): number {
  const [x, y] = [a, b].map((css) => {
    const [r, g, bl] = rgb(css).map((c) => (c / 255 <= 0.04045 ? c / 255 / 12.92 : ((c / 255 + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r! + 0.7152 * g! + 0.0722 * bl!;
  });
  return (Math.max(x!, y!) + 0.05) / (Math.min(x!, y!) + 0.05);
}

async function openChat(page: Page) {
  await page.goto(env.server.url);
  // Once the list is there, so is the phone's button for it.
  await expect(page.locator('.list .row').first()).toBeAttached();
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  await page.locator('.list .row').first().click();
}

async function openEditor(page: Page, name: string) {
  await pane(page).locator('article.msg button.name', { hasText: name }).last().click();
  await expect(pane(page).getByText('Dialogue color', { exact: true })).toBeVisible();
}

async function pick(page: Page, option: string) {
  const box = pane(page).getByRole('combobox', { name: 'Dialogue color' });
  // A list closes when the page scrolls, so scroll first and let it pass.
  await box.scrollIntoViewIfNeeded();
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  await box.click();
  await page.getByRole('option', { name: option, exact: true }).click();
}

test('off by default; the switch colors each group member from their picture, streaming and posted', { tag: '@phone' }, async ({ page, context }) => {
  await openChat(page);
  for (const name of NAMES) {
    await pane(page).getByRole('button', { name, exact: true }).and(pane(page).locator('.chip')).click();
    await expect(speech(page, name)).toHaveCount(2, { timeout: 20_000 });
    await expect(pane(page).locator('.md.streaming')).toHaveCount(0);
    expect(await colorOf(page, name)).toBe(THEME_DARK);
  }

  const settings = await context.newPage();
  await settings.goto(env.server.url);
  await settings.getByRole('button', { name: 'Settings', exact: true }).click();
  await settings.getByRole('button', { name: 'Theme and fonts…' }).click();
  await settings.getByRole('checkbox', { name: /their own color/ }).check();

  // The open chat follows with no reload.
  await expect.poll(() => colorOf(page, NAMES[0])).not.toBe(THEME_DARK);
  await expect.poll(() => colorOf(page, NAMES[1])).not.toBe(THEME_DARK);
  const [red, blue] = [await colorOf(page, NAMES[0]), await colorOf(page, NAMES[1])];
  expect(rgb(red)[0]).toBeGreaterThan(rgb(red)[2]);
  expect(rgb(blue)[2]).toBeGreaterThan(rgb(blue)[0]);
  for (const c of [red, blue]) expect(contrast(c, BG.dark)).toBeGreaterThanOrEqual(4.5);

  // A new reply has the color from its first spoken words on.
  await pane(page).locator('.chip', { hasText: NAMES[0] }).click();
  const streaming = pane(page).locator('.md.streaming q.dq').first();
  await expect(streaming).toBeVisible();
  // Each word redraws the block, and a replaced element reports no color, so
  // this retries on the current one while the reply still streams.
  await expect(streaming).toHaveCSS('color', red);
  await expect(pane(page).locator('.md.streaming')).toHaveCount(0, { timeout: 20_000 });
  expect(await colorOf(page, NAMES[0])).toBe(red);

  // The light theme gets darker shades of the same two.
  await settings.getByRole('radio', { name: 'Light' }).check();
  await expect.poll(async () => contrast(await colorOf(page, NAMES[0]), BG.light)).toBeGreaterThanOrEqual(4.5);
  await expect.poll(async () => contrast(await colorOf(page, NAMES[1]), BG.light)).toBeGreaterThanOrEqual(4.5);
  expect(await colorOf(page, NAMES[0])).not.toBe(await colorOf(page, NAMES[1]));
  await settings.getByRole('radio', { name: 'Dark' }).check();
  await expect.poll(() => colorOf(page, NAMES[0])).toBe(red);
});

test('the editor sets a color, keeps the theme or goes back to the picture', { tag: '@phone' }, async ({ page, context }) => {
  await openChat(page);
  const editor = await context.newPage();
  await openChat(editor);
  await expect.poll(() => colorOf(page, NAMES[0])).not.toBe(THEME_DARK);
  const fromPicture = await colorOf(page, NAMES[0]);
  const other = await colorOf(page, NAMES[1]);

  await openEditor(editor, NAMES[0]);
  const sample = editor.getByTestId('dialogue-sample').locator('q.dq');
  await expect(sample).toHaveCSS('color', fromPicture);
  // The fields beside the picture fit a phone.
  for (const field of [pane(editor).getByLabel('Name', { exact: true }), pane(editor).getByRole('combobox', { name: 'Card version chats use' })]) {
    const at = (await field.boundingBox())!;
    expect(at.x + at.width).toBeLessThanOrEqual(editor.viewportSize()!.width);
  }

  await pick(editor, 'My own color');
  await editor.getByLabel('Pick the dialogue color').fill('#80ff80');
  await expect(sample).toHaveCSS('color', 'rgb(128, 255, 128)');
  await expect.poll(() => colorOf(page, NAMES[0])).toBe('rgb(128, 255, 128)');
  expect(await colorOf(page, NAMES[1])).toBe(other);
  const { entries } = await env.api.get('/api/settings?scope=user');
  expect(entries[`dialogue.color.${ids[0]}`].value).toBe('#80ff80');

  await pick(editor, 'Same as the theme');
  await expect.poll(() => colorOf(page, NAMES[0])).toBe(THEME_DARK);
  await pick(editor, 'From the picture');
  await expect.poll(() => colorOf(page, NAMES[0])).toBe(fromPicture);
});

test('with colors off, the editor offers to turn them on', { tag: '@phone' }, async ({ page }) => {
  await env.api.setUserSetting('ui.dialogue_colors', false);
  await openChat(page);
  await expect(speech(page, NAMES[0]).last()).toHaveCSS('color', THEME_DARK);
  await openEditor(page, NAMES[0]);
  await page.getByRole('button', { name: 'Color each character' }).click();
  await expect(page.getByTestId('dialogue-sample').locator('q.dq')).not.toHaveCSS('color', THEME_DARK);
});
