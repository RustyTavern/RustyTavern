// SPDX-License-Identifier: AGPL-3.0-or-later

// A server that swapped the model of a profile for another one, and what a
// server is called (#1235).

import { expect, type Page, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { choose } from '../lib/select.ts';
import { cleanScratch } from '../lib/server.ts';
import { openSettings } from '../lib/settings.ts';

let env: Env;
const fakes: FakeModel[] = [];

test.beforeAll(async () => {
  env = await seededServer('model-gone', { cards: 1, chats: 1, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  for (const f of fakes) await f.close();
  cleanScratch();
});

/** A server of its own for each scenario. */
async function serving(options: { models: string[]; owner?: string }): Promise<FakeModel> {
  const fake = await startFakeModel({ kind: 'openai', ...options });
  fakes.push(fake);
  return fake;
}

const connections = async (page: Page) => {
  await page.goto(env.server.url);
  await openSettings(page, 'Connections');
};
const row = (page: Page, name: string) => page.locator('.cn li').filter({ has: page.locator('b', { hasText: name }) });
const card = (page: Page, fake: FakeModel) => page.locator('.cn .server').filter({ hasText: fake.url });
const edit = (page: Page, name: string) => page.getByRole('button', { name: `Edit ${name}`, exact: true }).click();
const saved = async (name: string) => (await env.api.get('/api/connections')).find((c: { name: string }) => c.name === name);
const gone = (model: string) => `The server does not list ${model} any more.`;

scenario('Check again shows what the server has when the model of a profile is gone', async ({ page }) => {
  await Given('a profile whose model the server swapped for another', async () => {
    const fake = await serving({ models: ['old-a'] });
    await env.api.addConnection(`${fake.url}/v1`, { name: 'Checked', model: 'old-a' });
    fake.setModels(['new-a']);
    await connections(page);
  });

  await When('it is checked again', () => row(page, 'Checked').getByRole('button', { name: 'Check again' }).click());

  await Then('its row says that the model is gone', () => expect(row(page, 'Checked')).toContainText(gone('old-a')));
  await And('offers the one that is listed', async () => {
    await page.getByRole('combobox', { name: 'Model for Checked' }).click();
    await expect(page.getByRole('option', { name: 'new-a', exact: true })).toBeVisible();
  });
});

scenario('the one listed model can be picked on the Edit page', async ({ page }) => {
  const p = page.locator('.profile');
  await Given('a profile that was checked after its model was swapped', async () => {
    const fake = await serving({ models: ['old-b'] });
    const c = await env.api.addConnection(`${fake.url}/v1`, { name: 'Swapped', model: 'old-b' });
    fake.setModels(['new-b']);
    await env.api.post(`/api/connections/${c.id}/refresh`, {}).catch(() => {});
    await connections(page);
  });

  await When('the listed model is picked there', async () => {
    await edit(page, 'Swapped');
    await expect(p).toContainText(gone('old-b'), { timeout: 5000 });
    await choose(p.getByRole('combobox', { name: 'Model' }), 'new-b');
  });

  await Then('the profile has it', () => expect.poll(async () => (await saved('Swapped')).caps.model).toBe('new-b'));
  await And('the note is gone', () => expect(p).not.toContainText(gone('old-b')));
});

scenario('a server with one model has a picker on the Edit page', async ({ page }) => {
  await Given('a profile with the only model of its server', async () => {
    const fake = await serving({ models: ['single'] });
    await env.api.addConnection(`${fake.url}/v1`, { name: 'Single', model: 'single' });
    await connections(page);
  });
  await When('its page is opened', () => edit(page, 'Single'));
  await Then('the model is in a picker', () => expect(page.locator('.profile').getByRole('combobox', { name: 'Model' })).toContainText('single', { timeout: 5000 }));
});

scenario('a check tells the other profiles of the server too', async ({ page }) => {
  await Given('two profiles with one model, which the server swapped', async () => {
    const fake = await serving({ models: ['old-c'] });
    await env.api.addConnection(`${fake.url}/v1`, { name: 'One of two', model: 'old-c' });
    await env.api.addConnection(`${fake.url}/v1`, { name: 'Other of two', model: 'old-c' });
    fake.setModels(['new-c']);
    await connections(page);
  });

  await When('one is checked and the other one is opened', async () => {
    const answered = page.waitForResponse('**/refresh');
    await row(page, 'One of two').getByRole('button', { name: 'Check again' }).click();
    await answered;
    await edit(page, 'Other of two');
  });

  const p = page.locator('.profile');
  await Then('it says that its model is gone', () => expect(p).toContainText(gone('old-c')));
  await And('offers the one that is listed', async () => {
    await p.getByRole('combobox', { name: 'Model' }).click();
    await expect(page.getByRole('option', { name: 'new-c', exact: true })).toBeVisible();
  });
});

scenario('a KoboldCpp that is added as vLLM is not called vLLM', async ({ page }) => {
  const fake = await Given('a KoboldCpp', () => serving({ models: ['koboldcpp/a'], owner: 'koboldcpp' }));
  await And('the Connections page', async () => {
    await env.api.post('/api/endpoints/approve', { url: fake.url });
    await connections(page);
  });

  await When('its OpenAI-style address is checked with vLLM picked', async () => {
    await choose(page.getByRole('combobox', { name: 'Service', exact: true }), 'vLLM');
    await page.getByRole('textbox', { name: 'Server address' }).fill(`${fake.url}/v1`);
    await page.getByRole('button', { name: 'Check', exact: true }).click();
  });

  const dialog = page.getByRole('dialog', { name: 'Server found' });
  await Then('it is called what it is used as', () => expect(dialog).toContainText('OpenAI-compatible (text)'));
  await And('not vLLM', () => expect(dialog).not.toContainText('vLLM'));
});

scenario('a check takes a wrong vLLM label away', async ({ page }) => {
  await Given('a KoboldCpp that is saved as vLLM', async () => {
    const fake = await serving({ models: ['koboldcpp/b'] });
    await env.api.addConnection(`${fake.url}/v1`, { name: 'Mislabeled', service: 'vllm' });
    fake.setOwner('koboldcpp');
    await connections(page);
    await expect(row(page, 'Mislabeled')).toContainText('vLLM');
  });
  await When('it is checked again', () => row(page, 'Mislabeled').getByRole('button', { name: 'Check again' }).click());
  await Then('it is not called vLLM', () => expect(row(page, 'Mislabeled')).not.toContainText('vLLM'));
});

scenario('the service of a connection can be changed', async ({ page }) => {
  const fake = await Given('a server saved as vLLM that does not say what it is', async () => {
    const f = await serving({ models: ['quiet'] });
    await env.api.addConnection(`${f.url}/v1`, { name: 'Quiet', service: 'vllm' });
    await connections(page);
    return f;
  });
  await When('no service is picked for it', () => choose(card(page, fake).getByRole('combobox', { name: 'Service at' }), 'Other OpenAI-compatible'));
  await Then('its profile is not called vLLM', async () => {
    await expect(row(page, 'Quiet')).toContainText('OpenAI-compatible (text)');
    expect((await saved('Quiet')).caps.service).toBeUndefined();
  });
});

scenario('a service that the server says it is not is refused', async ({ page }) => {
  const fake = await Given('a connection to a KoboldCpp', async () => {
    const f = await serving({ models: ['koboldcpp/c'], owner: 'koboldcpp' });
    await env.api.addConnection(`${f.url}/v1`, { name: 'Named' });
    await connections(page);
    return f;
  });
  const service = card(page, fake).getByRole('combobox', { name: 'Service at' });
  await When('vLLM is picked for it', () => choose(service, 'vLLM'));
  await Then('an error says why', () => expect(page.getByText(/says it is KoboldCpp/)).toBeVisible());
  await And('nothing changes', () => expect(service).toContainText('Other OpenAI-compatible'));
});

scenario('a marked profile says when its model is listed again', async ({ page }) => {
  await Given('two profiles with one model, one of them checked while it was gone', async () => {
    const fake = await serving({ models: ['old-d'] });
    const c = await env.api.addConnection(`${fake.url}/v1`, { name: 'Marked', model: 'old-d' });
    await env.api.addConnection(`${fake.url}/v1`, { name: 'Neighbor', model: 'old-d' });
    fake.setModels(['new-d']);
    await env.api.post(`/api/connections/${c.id}/refresh`, {});
    fake.setModels(['old-d']);
    await connections(page);
  });
  await When('the model is back and the other profile is checked', () => row(page, 'Neighbor').getByRole('button', { name: 'Check again' }).click());
  await Then('the marked one asks for a check', () => expect(row(page, 'Marked')).toContainText('The server lists old-d again.'));
  await And('the checked one does not', () => expect(row(page, 'Neighbor')).not.toContainText('The server'));
});

scenario('a hosted service that joins two connections asks first', async ({ page }) => {
  const url = await Given('a text connection and a DeepSeek one at one address', async () => {
    const fake = await serving({ models: ['proxied'] });
    await env.api.addConnection(`${fake.url}/v1`, { name: 'Plain one', model: 'proxied' });
    await env.api.addConnection(`${fake.url}/v1`, { name: 'Hosted one', model: 'proxied', service: 'deepseek' });
    await connections(page);
    return fake.url;
  });
  const plain = page.locator('.cn .server').filter({ hasText: url }).filter({ hasText: 'Plain one' });
  await When('DeepSeek is picked for the text one', () => choose(plain.getByRole('combobox', { name: 'Service at' }), 'DeepSeek'));
  await Then('the page names what it becomes one with', () => expect(page.getByRole('alertdialog')).toContainText('Hosted one'));
  await And('no leaves both as they are', async () => {
    await page.getByRole('alertdialog').getByRole('button', { name: 'Cancel' }).click();
    expect((await saved('Plain one')).server_id).not.toBe((await saved('Hosted one')).server_id);
  });
});
