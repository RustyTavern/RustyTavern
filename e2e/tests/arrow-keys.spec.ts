// SPDX-License-Identifier: AGPL-3.0-or-later

// Menus and tabs work from the keyboard (#752).

import { expect, type Page, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('arrow-keys', { cards: 3, chats: 3, quickReplies: false });
  // The prompt view needs a connection.
  model = await startFakeModel({ kind: 'kobold', reply: 'Noted.', delayMs: 5 });
  await env.api.addConnection(model.url);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

const box = (page: Page) => page.locator('.pane:not(.hidden)').getByRole('textbox', { name: 'Message' });
const chatMenu = (page: Page) => page.getByRole('button', { name: 'Chat menu' });
const items = (page: Page) => page.getByRole('menuitem');
const tabs = (page: Page) => page.getByRole('tab');

/** Opens the first `count` chats, each in a tab of its own. The last one is shown. */
async function openChats(page: Page, count: number) {
  await page.goto(env.server.url);
  for (let i = 0; i < count; i++) {
    await page.locator('.list .row').nth(i).click({ modifiers: i ? ['Control'] : [] });
    await expect(tabs(page)).toHaveCount(i + 1);
  }
  await expect(box(page)).toBeFocused();
}

async function openChatMenu(page: Page) {
  await openChats(page, 1);
  await chatMenu(page).focus();
  await page.keyboard.press('Enter');
  await expect(items(page).first()).toBeVisible();
}

scenario('a menu opened from the keyboard focuses its first item', async ({ page }) => {
  await Given('the chat menu button has focus', async () => {
    await openChats(page, 1);
    await chatMenu(page).focus();
  });
  await When('Enter is pressed', () => page.keyboard.press('Enter'));
  await Then('the first item has focus', () => expect(items(page).first()).toBeFocused());
});

scenario('a menu passes over an item that is switched off', async ({ page }) => {
  await Given('an empty message box, so there is nothing to add', () => openChats(page, 1));
  await When('the menu beside the box is opened', () => page.locator('.composer').getByRole('button', { name: 'More actions' }).press('Enter'));
  await Then('the first item is off', () => expect(items(page).first()).toBeDisabled());
  await And('the second has focus', () => expect(items(page).nth(1)).toBeFocused());
});

scenario('arrows, Home and End move through a menu', async ({ page }) => {
  await Given('an open chat menu', () => openChatMenu(page));
  const seen: string[] = [];
  const names = await items(page).allInnerTexts();
  await When('Down, Up, Up, Down, End and Home are pressed', async () => {
    for (const key of ['ArrowDown', 'ArrowUp', 'ArrowUp', 'ArrowDown', 'End', 'Home']) {
      await page.keyboard.press(key);
      seen.push(await page.evaluate(() => (document.activeElement as HTMLElement).innerText));
    }
  });
  await Then('focus goes item by item and wraps at the ends', () =>
    expect(seen).toEqual([names[1], names[0], names.at(-1), names[0], names.at(-1), names[0]]));
});

scenario('Esc closes a menu and gives focus back to its button', async ({ page }) => {
  await Given('the chat menu with its second item focused', async () => {
    await openChatMenu(page);
    await items(page).nth(1).focus();
  });
  await When('Esc is pressed', () => page.keyboard.press('Escape'));
  await Then('the menu is closed', () => expect(items(page)).toHaveCount(0));
  await And('its button has focus', () => expect(chatMenu(page)).toBeFocused());
});

scenario('Tab closes a menu and goes on from its button', async ({ page }) => {
  await Given('an open chat menu', () => openChatMenu(page));
  await When('Tab is pressed', () => page.keyboard.press('Tab'));
  await Then('the menu is closed', () => expect(items(page)).toHaveCount(0));
  await And('the button comes right before what has focus', async () => {
    await page.keyboard.press('Shift+Tab');
    await expect(chatMenu(page)).toBeFocused();
  });
});

scenario('a dialog opened from a menu gives focus back to the menu button', async ({ page }) => {
  await Given('the Rename dialog, opened from the chat menu', async () => {
    await openChatMenu(page);
    await page.getByRole('menuitem', { name: 'Rename' }).press('Enter');
    await expect(page.getByRole('dialog')).toBeVisible();
  });
  await When('it is closed', () => page.keyboard.press('Escape'));
  await Then('the chat menu button has focus', () => expect(chatMenu(page)).toBeFocused());
});

scenario('a tab menu gives focus back to its tab', async ({ page }) => {
  await Given('the menu of the first of two tabs, opened from the keyboard', async () => {
    await openChats(page, 2);
    await tabs(page).first().focus();
    await page.keyboard.press('Shift+F10');
    await items(page).first().focus();
  });
  await When('Esc is pressed', () => page.keyboard.press('Escape'));
  await Then('the tab has focus', () => expect(tabs(page).first()).toBeFocused());
});

scenario('the tab bar is one Tab stop, on the selected tab', async ({ page }) => {
  await Given('three open tabs, the last one selected', () => openChats(page, 3));
  const stops = await When('Tab is pressed through the whole page', async () => {
    await page.evaluate(() => (document.activeElement as HTMLElement).blur());
    const found: string[] = [];
    for (let i = 0; i < 80; i++) {
      await page.keyboard.press('Tab');
      const at = await page.evaluate(() => {
        const el = document.activeElement;
        if (!el?.closest('.bar')?.querySelector('[role="tab"]') || !el.closest('.tab')) return null;
        return `${el.getAttribute('role') ?? el.tagName} ${el.getAttribute('aria-selected')}`;
      });
      if (at) found.push(at);
      else if (found.length) break;
    }
    return found;
  });
  await Then('only the selected tab was a stop', () => expect(stops).toEqual(['tab true']));
});

scenario('arrows, Home and End move along the tab bar', async ({ page }) => {
  await Given('three open tabs, the last one selected and focused', async () => {
    await openChats(page, 3);
    await tabs(page).nth(2).focus();
  });
  const seen: number[] = [];
  await When('Right, Right, Left, End and Home are pressed', async () => {
    for (const key of ['ArrowRight', 'ArrowRight', 'ArrowLeft', 'End', 'Home']) {
      await page.keyboard.press(key);
      seen.push(await tabs(page).evaluateAll((els) => els.indexOf(document.activeElement as HTMLElement)));
    }
  });
  await Then('focus moves tab by tab and wraps', () => expect(seen).toEqual([0, 1, 0, 2, 0]));
  await And('the last tab is still the open one', () => expect(tabs(page).nth(2)).toHaveAttribute('aria-selected', 'true'));
});

scenario('a tab reached with the arrows opens with Enter', async ({ page }) => {
  await Given('the first of two tabs, reached with Left', async () => {
    await openChats(page, 2);
    await tabs(page).nth(1).focus();
    await page.keyboard.press('ArrowLeft');
  });
  await When('Enter is pressed', () => page.keyboard.press('Enter'));
  await Then('that tab is open', () => expect(tabs(page).first()).toHaveAttribute('aria-selected', 'true'));
});

scenario('Delete closes the focused tab and keeps focus in the tab bar', async ({ page }) => {
  const left = await Given('three open tabs, the last one selected and focused', async () => {
    await openChats(page, 3);
    await tabs(page).nth(2).focus();
    return (await tabs(page).allInnerTexts()).slice(0, 2);
  });
  await When('Delete is pressed', () => page.keyboard.press('Delete'));
  await Then('only the other two are left', () => expect(tabs(page)).toHaveText(left.map((s) => s.replace('×', '').trim())));
  await And('the one before it has focus', () => expect(tabs(page).nth(1)).toBeFocused());
});

scenario('an arrow shows the next tab of the prompt view', async ({ page }) => {
  await Given('the prompt view with its first tab focused', async () => {
    await openChats(page, 1);
    await page.locator('.composer').getByRole('button', { name: 'More actions' }).click();
    await page.getByRole('menuitem', { name: /See and edit the prompt/ }).click();
    await page.getByRole('dialog').getByRole('tab').first().focus();
  });
  await When('Right is pressed', () => page.keyboard.press('ArrowRight'));
  const second = page.getByRole('dialog').getByRole('tab').nth(1);
  await Then('the second tab has focus', () => expect(second).toBeFocused());
  await And('it is the one shown', () => expect(second).toHaveAttribute('aria-selected', 'true'));
});

scenario('close buttons stand beside the tabs, not inside them', async ({ page }) => {
  await Given('two open tabs', () => openChats(page, 2));
  const title = await When('the first tab is read', () => tabs(page).first().locator('.t').innerText());
  await Then('no tab holds a button', () => expect(tabs(page).getByRole('button')).toHaveCount(0));
  await And('its close button says which tab it closes', () =>
    expect(page.locator('.bar').getByRole('button', { name: 'Close tab' }).first()).toHaveAccessibleDescription(title));
  await And('the tabs belong to the tab list', () => expect(page.getByRole('tablist').first()).toHaveAttribute('aria-owns', /\S+ \S+/));
});
