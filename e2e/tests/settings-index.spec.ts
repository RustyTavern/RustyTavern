// SPDX-License-Identifier: AGPL-3.0-or-later

// Settings (#761, ARCHITECTURE.md 13.1): the index beside the open page, or
// before it where only one fits, and the box that finds a setting.

import { expect, test, type Locator, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { indexRow, openSettings, settingsIndex, settingsPage } from '../lib/settings.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('settings-index', { cards: 2, chats: 2, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const PAGES = [
  'Connections', 'Reply settings', 'Presets', 'Prompt', 'Tools and skills',
  'Personas', 'World Info', 'Long chats', 'Memory books', 'Regex scripts',
  'Appearance', 'Tabs and notifications', 'Keyboard', 'Extensions',
  'Characters', 'Search', 'Files and SillyTavern', 'Copy to another server',
  'Account and devices', 'Approved addresses', 'Undo settings changes', 'Server',
];

const phone = () => test.info().project.name === 'phone';
const findBox = (page: Page) => page.getByRole('searchbox', { name: 'Find a setting' });
const marked = (page: Page) => page.locator('[data-marked]');
const pane = (page: Page, which: 'main' | 'side') => page.locator(`.pane[data-pane="${which}"]`);
const tabs = (page: Page) => page.locator('.bar [role="tab"]');

async function openChat(page: Page, n = 0): Promise<void> {
  if (phone()) await page.getByRole('button', { name: 'Chats', exact: true }).click();
  await page.locator('.list .row').nth(n).click();
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
}

/** In the view of the page it is on, not only somewhere in the document. */
async function onScreen(el: Locator): Promise<void> {
  await expect(el).toBeInViewport();
}

test('every page opens from the index, which marks it', { tag: '@phone' }, async ({ page }) => {
  await page.goto(env.server.url);
  await openSettings(page);
  await expect(settingsIndex(page).locator('[data-page]')).toHaveText(PAGES);
  for (const group of ['Replies', 'Story', 'App', 'Library and files', 'Account and server']) {
    await expect(settingsIndex(page).getByRole('heading', { name: group, exact: true })).toBeVisible();
  }
  for (const name of PAGES) {
    await indexRow(page, name).click();
    await expect(settingsPage(page, name).getByRole('heading', { name, level: 1, exact: true })).toBeVisible();
    if (phone()) {
      await expect(settingsIndex(page)).toBeHidden();
      await page.getByRole('button', { name: 'All settings' }).click();
      await expect(indexRow(page, name)).toBeFocused();
    } else {
      await expect(settingsIndex(page).locator('[aria-current="page"]')).toHaveText(name);
    }
  }
});

test('a setting is found with the keyboard, opened and marked', { tag: '@phone' }, async ({ page }) => {
  await page.goto(env.server.url);
  await openSettings(page);
  await findBox(page).fill('repetition');
  const hits = page.locator('[data-found]');
  await expect(page.getByRole('status').filter({ hasText: /^\d+ settings for “repetition”$/ })).toBeVisible();
  await expect(hits.first()).toContainText('Reply settings');

  await findBox(page).press('ArrowDown');
  await expect(hits.nth(0)).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(hits.nth(1)).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('ArrowUp');
  await expect(findBox(page)).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');

  await expect(settingsPage(page, 'Reply settings')).toBeVisible();
  await expect(marked(page)).toContainText('Repetition penalty');
  await onScreen(marked(page));
  await expect(page.getByRole('spinbutton', { name: 'Repetition penalty', exact: true })).toBeVisible();
});

test('a search with no match says so, and Escape empties the box', { tag: '@phone' }, async ({ page }) => {
  await page.goto(env.server.url);
  await openSettings(page);
  await findBox(page).fill('zebra crossing');
  await expect(page.getByText('No setting matches “zebra crossing”. Try another word.')).toBeVisible();
  await findBox(page).press('Escape');
  await expect(findBox(page)).toHaveValue('');
  await expect(indexRow(page, 'Personas')).toBeVisible();
});

test('a word from a help text finds a setting inside a closed section', async ({ page }) => {
  await page.goto(env.server.url);
  await openSettings(page);
  await findBox(page).fill('combine prompt');
  await findBox(page).press('Enter');
  await expect(settingsPage(page, 'Long chats')).toBeVisible();
  await onScreen(marked(page).getByRole('textbox', { name: 'Combine prompt' }));
});

test('every setting can be found, and its result leads to it', async ({ page }) => {
  test.setTimeout(180_000);
  await page.goto(env.server.url);
  await openSettings(page);
  // Every setting is found by the name of its page.
  let seen = 0;
  for (const name of PAGES) {
    await findBox(page).fill(name);
    const ids = await page.locator('[data-found]').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.found!));
    const own = await indexIds(ids, name, page);
    for (const id of own) {
      await findBox(page).fill(name);
      await page.locator(`[data-found="${id}"]`).click();
      const setting = id.slice(id.indexOf(':') + 1);
      await expect(marked(page), id).toHaveAttribute('data-setting', new RegExp(`(^| )${setting.replaceAll('.', '\\.')}( |$)`));
      await onScreen(marked(page));
      seen++;
    }
  }
  expect(seen).toBeGreaterThan(90);
});

/** The results for settings of the page called `name`. */
async function indexIds(ids: string[], name: string, page: Page): Promise<string[]> {
  const own = await page.locator('[data-found]').evaluateAll(
    (els, n) => els.filter((e) => e.querySelector('.name + .muted')?.textContent === n).map((e) => (e as HTMLElement).dataset.found!),
    name,
  );
  return ids.filter((i) => i.includes(':') && own.includes(i));
}

test('the open page and typed text are still there after another page and a tab switch', { tag: '@phone' }, async ({ page }) => {
  await page.goto(env.server.url);
  await openChat(page);
  await openSettings(page, 'Connections');
  await page.getByRole('textbox', { name: 'Server address' }).fill('http://127.0.0.1:59999');
  if (phone()) await page.getByRole('button', { name: 'All settings' }).click();
  await indexRow(page, 'Keyboard').click();
  await expect(settingsPage(page, 'Keyboard')).toBeVisible();
  await expect(settingsPage(page, 'Connections')).toBeHidden();
  if (phone()) await page.getByRole('button', { name: 'All settings' }).click();
  await indexRow(page, 'Connections').click();
  await expect(page.getByRole('textbox', { name: 'Server address' })).toHaveValue('http://127.0.0.1:59999');

  await tabs(page).nth(0).click();
  await tabs(page).nth(1).click();
  await expect(page.getByRole('textbox', { name: 'Server address' })).toHaveValue('http://127.0.0.1:59999');
});

test('closing Settings asks about unsaved changes on a page that is not in front', { tag: '@phone' }, async ({ page }) => {
  await page.goto(env.server.url);
  await openSettings(page, 'Appearance');
  await page.getByRole('textbox', { name: 'Custom CSS' }).fill('body { color: red; }');
  if (phone()) await page.getByRole('button', { name: 'All settings' }).click();
  await indexRow(page, 'Keyboard').click();
  await page.locator('.bar .tab').nth(0).getByRole('button', { name: /close/i }).click();
  const ask = page.getByRole('alertdialog').or(page.getByRole('dialog'));
  await expect(ask).toContainText('Custom CSS');
  await ask.getByRole('button', { name: /discard/i }).click();
  await expect(tabs(page)).toHaveCount(0);
});

test('Ctrl+click and middle-click open a page in a tab of its own', async ({ page }) => {
  await page.goto(env.server.url);
  await openSettings(page, 'Personas');
  await indexRow(page, 'World Info').click({ modifiers: ['Control'] });
  await expect(tabs(page)).toHaveText([/Settings/, /World Info/]);
  await expect(settingsIndex(page)).toBeHidden();
  await expect(page.getByRole('heading', { name: 'World Info', level: 1 })).toBeVisible();
  await tabs(page).nth(0).click();
  await expect(settingsPage(page, 'Personas')).toBeVisible();
  await indexRow(page, 'Keyboard').click({ button: 'middle' });
  await expect(tabs(page)).toHaveText([/Settings/, /Keyboard/, /World Info/]);
  await page.reload();
  await expect(page.getByRole('heading', { name: 'Keyboard', level: 1 })).toBeVisible();
});

test('tabs saved before there was an index still open', { tag: '@phone' }, async ({ page }) => {
  const kinds = {
    generation: 'Reply settings', prompt_format: 'Prompt', summaries: 'Long chats', devices: 'Account and devices',
    admin: 'Server', cleanup: 'Clean up', presets: 'Presets', regex: 'Regex scripts',
  };
  for (const [kind, name] of Object.entries(kinds)) {
    // Set before the page starts: a page that is still starting saves its own tabs over them.
    const old = await page.context().newPage();
    await old.addInitScript((k) => localStorage.setItem('rt.tabs', JSON.stringify({ tabs: [{ kind: k }], active: 0, side: null, focused: 'main' })), kind);
    await old.goto(env.server.url);
    await expect(tabs(old)).toHaveText(new RegExp(name));
    await expect(old.getByRole('heading', { name, level: 1, exact: true })).toBeVisible();
    await old.close();
  }
});

test('beside a chat, a narrow Settings shows the index or the page', async ({ page }) => {
  await page.goto(env.server.url);
  await openChat(page);
  await openSettings(page);
  await tabs(page).nth(1).click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Open beside' }).click();
  await expect(pane(page, 'main').getByRole('textbox', { name: 'Message' })).toBeVisible();

  const side = pane(page, 'side');
  await expect(side.getByRole('navigation', { name: 'Settings pages' })).toBeVisible();
  await indexRow(page, 'Personas').click();
  await expect(settingsPage(page, 'Personas')).toBeVisible();
  await expect(settingsIndex(page)).toBeHidden();
  await side.getByRole('button', { name: 'All settings' }).click();
  await expect(settingsIndex(page)).toBeVisible();

  await findBox(page).fill('temperature');
  await findBox(page).press('Enter');
  await onScreen(marked(page));
  await expect(pane(page, 'main').getByRole('textbox', { name: 'Message' })).toBeVisible();
  // The browser's back button does what it does on a phone.
  await page.goBack();
  await expect(settingsIndex(page)).toBeVisible();
});

test('on a phone, back goes from a page to the index, then to the chat list', { tag: '@phone' }, async ({ page }) => {
  test.skip(!phone(), 'one pane on a phone');
  await page.goto(env.server.url);
  await openSettings(page, 'Personas');
  await page.goBack();
  await expect(settingsIndex(page)).toBeVisible();
  await page.goBack();
  await expect(page.locator('.list .row').first()).toBeVisible();
});

test('a link in a page opens the page it names, inside Settings', { tag: '@phone' }, async ({ page }) => {
  await page.goto(env.server.url);
  if (phone()) await page.getByRole('button', { name: 'Chats', exact: true }).click();
  await page.getByRole('button', { name: /^Trash/ }).filter({ visible: true }).first().click();
  await page.getByRole('button', { name: 'Clean up chats and characters…' }).filter({ visible: true }).click();
  await expect(settingsPage(page, 'Clean up')).toBeVisible();
  if (phone()) {
    // It came from the trash, so back returns there.
    await page.goBack();
    await expect(page.getByRole('heading', { name: 'Trash', level: 1 })).toBeVisible();
  } else {
    await expect(settingsIndex(page).locator('[aria-current="page"]')).toHaveText('Characters');
    await expect(tabs(page)).toHaveText([/Trash/, /Settings/]);
  }
});

test('an account that is not an administrator does not see Server', { tag: '@phone' }, async ({ page }) => {
  await page.route('**/api/auth/me', async (route) => {
    const response = await route.fetch();
    await route.fulfill({ response, json: { ...(await response.json()), admin: false } });
  });
  await page.goto(env.server.url);
  await openSettings(page);
  await expect(indexRow(page, 'Undo settings changes')).toBeVisible();
  await expect(indexRow(page, 'Server')).toHaveCount(0);
  await findBox(page).fill('hourly backups');
  await expect(page.getByText('No setting matches “hourly backups”. Try another word.')).toBeVisible();
});
