// SPDX-License-Identifier: AGPL-3.0-or-later

// Themes, fonts and custom CSS (UI-04): switching in every open tab with no
// reload, a SillyTavern theme file, a font per element, and custom CSS that
// safe mode and ?css=off leave out.

import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch, startServer } from '../lib/server.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('themes', { cards: 2, chats: 1, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const DARK = 'rgb(21, 23, 29)';
const LIGHT = 'rgb(247, 248, 250)';
const HARBOR = 'rgb(240, 230, 210)';

const background = (page: Page) => page.locator('body').evaluate((el) => getComputedStyle(el).backgroundColor);
const isBackground = (page: Page, color: string) => expect.poll(() => background(page)).toBe(color);

async function openAppearance(page: Page) {
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await page.getByRole('button', { name: 'Theme and fonts…' }).click();
  await expect(page.getByRole('heading', { name: 'Appearance', level: 1 })).toBeVisible();
}

const cssBox = (page: Page) => page.getByRole('textbox', { name: 'Custom CSS' });

test('switching the theme changes every open tab with no reload, and sticks', async ({ page, context }) => {
  await page.goto(env.server.url);
  const other = await context.newPage();
  await other.goto(env.server.url);
  await expect(other.getByRole('button', { name: 'Settings', exact: true })).toBeVisible();
  await isBackground(other, DARK);
  await other.evaluate(() => ((window as any).stayed = true));

  await openAppearance(page);
  await page.getByRole('radio', { name: 'Light' }).check();
  await isBackground(page, LIGHT);
  await isBackground(other, LIGHT);
  expect(await other.evaluate(() => (window as any).stayed)).toBe(true);

  const { entries } = await env.api.get('/api/settings?scope=user');
  expect(entries['ui.theme']).toMatchObject({ value: 'light' });
  expect(entries['ui.theme'].rev).toBeGreaterThan(0);

  await page.reload();
  await isBackground(page, LIGHT);
  await expect(page.locator('meta[name="theme-color"]')).toHaveAttribute('content', '#f7f8fa');
});

test('a SillyTavern theme imports, says what it ignored, and can be deleted and put back', async ({ page }) => {
  await page.goto(env.server.url);
  await openAppearance(page);
  await page.getByLabel('Import SillyTavern theme').setInputFiles(join(import.meta.dirname, '..', 'fixtures', 'st-theme.json'));
  await expect(page.getByRole('radio', { name: 'Harbor Paper' })).toBeChecked();
  await isBackground(page, HARBOR);
  await expect(page.getByText('Imported Harbor Paper. 7 colors from the file are in use.')).toBeVisible();
  await expect(page.getByTestId('theme-ignored').getByRole('listitem')).toHaveCount(10);
  await expect(page.getByTestId('theme-ignored')).toContainText('custom_css');

  await page.getByRole('button', { name: 'Delete the theme Harbor Paper' }).click();
  await isBackground(page, DARK);
  await expect(page.getByRole('radio', { name: 'Harbor Paper' })).toHaveCount(0);
  await page.getByRole('button', { name: 'Undo' }).click();
  await isBackground(page, HARBOR);

  await page.getByLabel('Import SillyTavern theme').setInputFiles({ name: 'preset.json', mimeType: 'application/json', buffer: Buffer.from('{"temp": 1}') });
  await expect(page.getByText(/This is not a SillyTavern theme/)).toBeVisible();
  await page.getByRole('radio', { name: 'Dark' }).check();
  await isBackground(page, DARK);
});

test('chat text, interface and code each take their own font and size', async ({ page, context }) => {
  await page.goto(env.server.url);
  const other = await context.newPage();
  await other.goto(env.server.url);
  await openAppearance(page);
  const group = (name: string) => page.getByRole('group', { name, exact: true });
  async function pickFont(part: string, font: string) {
    const box = group(part).getByRole('combobox');
    // A list closes when the page scrolls, so scroll first and let the
    // scroll event pass before opening it.
    await box.scrollIntoViewIfNeeded();
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
    await box.click();
    await page.getByRole('option', { name: font, exact: true }).click();
  }

  await pickFont('Chat text', 'Serif');
  await group('Chat text').getByRole('spinbutton').fill('20');
  await group('Chat text').getByRole('spinbutton').press('Enter');
  await group('Interface').getByRole('spinbutton').fill('18');
  await group('Interface').getByRole('spinbutton').press('Enter');
  await pickFont('Code', 'Another font…');
  await group('Code').getByRole('textbox', { name: 'Font name' }).fill('Fira Code');

  const look = (p: Page) =>
    p.evaluate(() => {
      const s = getComputedStyle(document.documentElement);
      return { ui: s.fontSize, chat: s.getPropertyValue('--chat-font-size'), family: s.getPropertyValue('--chat-font'), mono: s.getPropertyValue('--mono') };
    });
  const want = { ui: '18px', chat: '20px', family: "Georgia, 'Times New Roman', serif", mono: "'Fira Code', monospace" };
  await expect.poll(() => look(page)).toEqual(want);
  await expect.poll(() => look(other)).toEqual(want);

  // A message shows it, and the interface around it keeps its own font.
  await other.locator('.list .row').first().click();
  const message = await other.locator('.md').first().evaluate((el) => [getComputedStyle(el).fontSize, getComputedStyle(el).fontFamily]);
  expect(message).toEqual(['20px', 'Georgia, "Times New Roman", serif']);
  expect(await other.locator('.list .row').first().evaluate((el) => getComputedStyle(el).fontFamily)).toContain('system-ui');

  await page.reload();
  await expect.poll(() => look(page)).toEqual(want);
  await openAppearance(page);
  for (const name of ['Chat text', 'Interface', 'Code']) await group(name).getByRole('button', { name: 'Reset' }).click();
  expect((await look(page)).ui).toBe('15px');
});

test('custom CSS wins over the theme, survives a conflicting edit, and safe mode and ?css=off leave it out', async ({ page }) => {
  await page.goto(env.server.url);
  await openAppearance(page);
  await cssBox(page).fill(':root { --bg: #010203; }');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await isBackground(page, 'rgb(1, 2, 3)');

  // Someone else saves while this text is being written.
  await cssBox(page).fill(':root { --bg: #040506; }');
  await env.api.setUserSetting('ui.custom_css', ':root { --bg: #070809; }');
  await isBackground(page, 'rgb(7, 8, 9)');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText(/The CSS was changed in another tab/)).toBeVisible();
  await expect(cssBox(page)).toHaveValue(':root { --bg: #040506; }');
  await isBackground(page, 'rgb(7, 8, 9)');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await isBackground(page, 'rgb(4, 5, 6)');

  await page.goto(`${env.server.url}/?css=off`);
  await isBackground(page, DARK);
  await expect(page.getByText('This page was opened without custom CSS.')).toBeVisible();

  await env.server.stop();
  env.server = await startServer({ dataDir: env.dataDir, port: env.server.port, args: ['--safe-mode'] });
  await page.goto(env.server.url);
  await expect(page.getByText('Custom CSS is off in safe mode.')).toBeVisible();
  await isBackground(page, DARK);
  await expect(cssBox(page)).toHaveValue(':root { --bg: #040506; }');

  // Leaving safe mode brings it back on the next load, not under this page.
  await env.api.post('/api/safe-mode/leave');
  await isBackground(page, DARK);
  await page.reload();
  await isBackground(page, 'rgb(4, 5, 6)');
});
