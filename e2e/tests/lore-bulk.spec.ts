// SPDX-License-Identifier: AGPL-3.0-or-later

// Several lorebook entries at once on the World Info page (PRM-12): move,
// copy, delete, undo, restore from the trash, and a stale book.

import { expect, type Page, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { choose } from '../lib/select.ts';
import { openSettings } from '../lib/settings.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
let isles = 0;
let ports = 0;

test.beforeAll(async () => {
  env = await seededServer('lore-bulk', { cards: 1, chats: 1, quickReplies: false });
});

test.beforeEach(async () => {
  // Fresh books each time, so one test's leftovers never decide another.
  for (const b of await env.api.get<any[]>('/api/lorebooks')) await env.api.post('/api/trash/delete', { kind: 'lorebook', id: b.id, base_rev: b.rev });
  const entry = (uid: number, comment: string) => ({ uid, comment, key: [comment.toLowerCase()], content: `About ${comment}.`, automationId: `keep-${uid}` });
  const make = async (name: string, list: ReturnType<typeof entry>[]) =>
    (await env.api.post<{ id: number }>('/api/lorebooks', { name, data: { entries: Object.fromEntries(list.map((e) => [e.uid, e])) } })).id;
  isles = await make('Isles', [entry(0, 'Fog'), entry(1, 'Reef'), entry(2, 'Cave'), entry(3, 'Cliff')]);
  ports = await make('Ports', [entry(1, 'Dock')]);
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

async function openIsles(page: Page) {
  await page.goto(env.server.url);
  await openSettings(page, 'World Info');
  await page.getByRole('button', { name: 'Isles', exact: true }).click();
  await expect(tick(page, 'Fog')).toBeVisible();
}

const tick = (page: Page, name: string) => page.getByRole('checkbox', { name: `Select ${name}`, exact: true });
const bar = (page: Page) => page.getByRole('toolbar', { name: 'Selected entries' });

async function names(id: number): Promise<string[]> {
  const b = await env.api.get<any>(`/api/lorebooks/${id}`);
  return Object.values<any>(b.data.entries).map((e) => e.comment).sort();
}

test('picked entries move to another book', async ({ page }) => {
  await openIsles(page);
  await expect(bar(page)).toHaveCount(0);
  await tick(page, 'Reef').check();
  await tick(page, 'Cave').check();
  await expect(bar(page)).toContainText('2 selected');
  await expect(bar(page).getByRole('button', { name: 'Move', exact: true })).toBeDisabled();
  await choose(bar(page).getByRole('combobox', { name: 'Lorebook to move or copy to' }), 'Ports');
  await bar(page).getByRole('button', { name: 'Move', exact: true }).click();
  await expect(page.getByText('Moved 2 entries to "Ports".')).toBeVisible();
  await expect(tick(page, 'Reef')).toHaveCount(0);
  await expect(bar(page)).toHaveCount(0);
  expect(await names(isles)).toEqual(['Cliff', 'Fog']);
  expect(await names(ports)).toEqual(['Cave', 'Dock', 'Reef']);
  const moved = Object.values<any>((await env.api.get<any>(`/api/lorebooks/${ports}`)).data.entries).find((e) => e.comment === 'Reef');
  expect(moved.automationId).toBe('keep-1');
});

test('every entry the search shows can be copied', async ({ page }) => {
  await openIsles(page);
  await page.getByPlaceholder('Search entries').fill('c');
  await expect(tick(page, 'Fog')).toHaveCount(0);
  await page.getByRole('checkbox', { name: 'Select all shown' }).check();
  await expect(bar(page)).toContainText('2 selected');
  await choose(bar(page).getByRole('combobox', { name: 'Lorebook to move or copy to' }), 'Ports');
  await bar(page).getByRole('button', { name: 'Copy', exact: true }).click();
  await expect(page.getByText('Copied 2 entries to "Ports".')).toBeVisible();
  expect(await names(isles)).toEqual(['Cave', 'Cliff', 'Fog', 'Reef']);
  expect(await names(ports)).toEqual(['Cave', 'Cliff', 'Dock']);
});

test('deleted entries come back with Undo and from the trash', async ({ page }) => {
  await openIsles(page);
  await tick(page, 'Fog').check();
  await tick(page, 'Reef').check();
  await bar(page).getByRole('button', { name: 'Delete selected' }).click();
  await expect(page.getByText('Moved 2 entries to the trash.')).toBeVisible();
  await expect(tick(page, 'Fog')).toHaveCount(0);
  await page.getByRole('button', { name: 'Undo', exact: true }).click();
  await expect(tick(page, 'Fog')).toBeVisible();
  await expect(tick(page, 'Reef')).toBeVisible();

  await tick(page, 'Cave').check();
  await bar(page).getByRole('button', { name: 'Delete selected' }).click();
  await expect(tick(page, 'Cave')).toHaveCount(0);
  await page.getByRole('button', { name: 'Trash', exact: true }).first().click();
  const row = page.getByRole('listitem').filter({ hasText: 'Cave (Isles)' });
  await expect(row).toContainText('lorebook entry');
  await row.getByRole('button', { name: 'Restore' }).click();
  await expect(row).toHaveCount(0);
  expect(await names(isles)).toEqual(['Cave', 'Cliff', 'Fog', 'Reef']);
});

test('a book changed meanwhile stops the move and keeps the selection', async ({ page }) => {
  await openIsles(page);
  await tick(page, 'Reef').check();
  await choose(bar(page).getByRole('combobox', { name: 'Lorebook to move or copy to' }), 'Ports');
  // Another device edits the target just before the first move lands. The
  // route stays: a request that starts while the last route is taken away
  // can be left without an answer (#827), and the page reloads the book then.
  let first = true;
  await page.route('**/entries/transfer', async (route) => {
    if (!first) return route.continue();
    first = false;
    const now = await env.api.get<any>(`/api/lorebooks/${ports}`);
    await env.api.post(`/api/lorebooks/${ports}/update`, { base_rev: now.rev, name: 'Harbors' });
    await route.continue();
  });
  const move = bar(page).getByRole('button', { name: 'Move', exact: true });
  await move.click();
  await expect(page.getByText('One of these lorebooks was changed somewhere else.', { exact: false })).toBeVisible();
  expect(await names(isles)).toEqual(['Cave', 'Cliff', 'Fog', 'Reef']);
  expect(await names(ports)).toEqual(['Dock']);
  await expect(tick(page, 'Reef')).toBeChecked();
  await move.click();
  await expect(page.getByText('Moved 1 entry to "Harbors".')).toBeVisible();
  expect(await names(ports)).toEqual(['Dock', 'Reef']);
});
