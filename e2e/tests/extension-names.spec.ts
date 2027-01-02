// SPDX-License-Identifier: AGPL-3.0-or-later

// Issue #708: an extension gets a message's text as people read it, with
// the names in place of {{user}} and {{char}}, beside the stored text.

import { expect, type Page, test } from '@playwright/test';
import { opId } from '../lib/api.ts';
import { enable, extension, install } from '../lib/extensions.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cardPng } from '../lib/seed.ts';
import { cleanScratch } from '../lib/server.ts';

const STORED = 'Hi {{user}}, I am {{char}}.';
let env: Env;

test.beforeAll(async () => {
  env = await seededServer('extension-names', { cards: 0, chats: 0, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

/** Draws both texts under each message. */
const VIEW = extension(
  'both-texts',
  `export default (rt) => rt.ui.messageRenderer({ id: 'r', mount: (slot) => slot.render([
    { type: 'text', text: 'Shown: ' + slot.message.shown },
    { type: 'text', text: 'Stored: ' + slot.message.text },
  ]) });`,
  { permissions: ['ui:message-renderer', 'chat:read'] },
);

/** Lists the chat in a panel, as it starts and after every change it is told of. */
const PANEL = extension(
  'chat-list',
  `export default async (rt) => {
    const panel = rt.ui.panel({ id: 'p', title: 'Chat list' });
    const draw = async () => {
      if (!(await rt.chat.current())) return;
      const { messages } = await rt.chat.history();
      await panel.render(messages.map((m) => ({ type: 'text', text: 'Shown: ' + m.shown })));
    };
    await panel.render([]);
    rt.chat.onOpen(draw);
    rt.chat.onChange(draw);
    await draw();
  };`,
  { permissions: ['ui:panel', 'chat:read'] },
);

/** A character, a persona and a chat of their own, so no scenario needs another. */
async function greeted() {
  const png = cardPng({ name: 'Ann', imageSeed: 1, firstMessage: STORED });
  await env.api.call('POST', `/api/characters/import?filename=Ann.png&op_id=${opId()}`, png);
  const ann = (await env.api.get<any>('/api/characters')).characters[0].id;
  const persona = await env.api.post<{ id: number; rev: number }>('/api/personas', { name: 'Rin', description: '', is_default: true });
  const { chat_id: chat } = await env.api.post<{ chat_id: number }>('/api/chats', { character_id: ann, title: 'Names' });
  return { chat, rename: (name: string) => env.api.post(`/api/personas/${persona.id}/update`, { base_rev: persona.rev, name }) };
}

async function turnOn(e: typeof VIEW) {
  await install(env.api, e);
  await enable(env.api, String(e.manifest.id));
}

async function openChat(page: Page, chat: number) {
  await page.goto(`${env.server.url}/#/chat/${chat}`);
  await expect(page.locator('article.msg').first()).toBeVisible();
}

const view = (page: Page) => page.getByRole('group', { name: 'both-texts' }).first();

const panel = (page: Page) => page.getByTestId('extension-panel');

async function openPanel(page: Page) {
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Chat list' }).click();
}

scenario('a message view gets the names, and the stored text as it was', async ({ page }) => {
  const { chat } = await Given('a greeting with name variables', greeted);
  await And('an extension that draws both texts of a message', () => turnOn(VIEW));
  await When('the chat is opened', () => openChat(page, chat));
  await Then('the shown text has the names', () => expect(view(page)).toContainText('Shown: Hi Rin, I am Ann.'));
  await And('the stored text has the variables', () => expect(view(page)).toContainText(`Stored: ${STORED}`));
});

scenario('a message view follows a persona that is renamed', async ({ page }) => {
  const { chat, rename } = await Given('a greeting with name variables', greeted);
  await And('its view on screen', async () => {
    await turnOn(VIEW);
    await openChat(page, chat);
    await expect(view(page)).toContainText(`Stored: ${STORED}`);
  });
  await When('the persona is renamed on another device', () => rename('Robin'));
  await Then('the view has the new name', () => expect(view(page)).toContainText('Shown: Hi Robin, I am Ann.'));
});

scenario('a panel that reads the chat before the page has loaded it gets the names', async ({ page }) => {
  const { chat } = await Given('a greeting with name variables', greeted);
  await And('an extension that reads the chat as it starts', () => turnOn(PANEL));
  await And('a chat that is slow to load', () =>
    page.route(new RegExp(`/api/chats/${chat}\\?`), async (route) => {
      await new Promise((r) => setTimeout(r, 2000));
      await route.continue();
    }),
  );
  await When('the page opens on the chat', async () => {
    await openChat(page, chat);
    await openPanel(page);
  });
  await Then('the panel has the names', () => expect(panel(page).getByText('Shown: Hi Rin, I am Ann.')).toBeVisible());
});

scenario('a panel follows a persona that is renamed', async ({ page }) => {
  const { chat, rename } = await Given('a greeting with name variables', greeted);
  await And('a panel that lists the chat', async () => {
    await turnOn(PANEL);
    await openChat(page, chat);
    await openPanel(page);
    await expect(panel(page).getByText(/^Shown: /)).toBeVisible();
  });
  await When('the persona is renamed on another device', () => rename('Robin'));
  await Then('the panel has the new name', () => expect(panel(page).getByText('Shown: Hi Robin, I am Ann.')).toBeVisible());
});
