// SPDX-License-Identifier: AGPL-3.0-or-later

// Starts that end because the port is taken do not lead to safe mode (#1322).
// How they mix with real failures is in crates/rt-server/src/tests/safemode.rs.

import { expect, test } from '@playwright/test';
import { type Server, cleanScratch, scratch, startServer } from '../lib/server.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';

const running: Server[] = [];

async function start(dataDir: string, port?: number): Promise<Server> {
  const server = await startServer({ dataDir, port });
  running.push(server);
  return server;
}

test.afterEach(async () => {
  await Promise.all(running.splice(0).map((s) => s.stop()));
  cleanScratch();
});

scenario('starting again and again on a port that is taken does not turn on safe mode', async ({ page }) => {
  const dataDir = scratch('refused');
  const { port } = await Given('a RustyTavern that runs on the port', () => start(scratch('first')));

  const server = await When('another one is refused that port three times and then started on a free one', async () => {
    for (let i = 0; i < 3; i++) await expect(start(dataDir, port)).rejects.toThrow('could not listen on');
    return start(dataDir);
  });

  await Then('its page opens', async () => {
    await page.goto(server.url);
    await expect(page.getByRole('button', { name: 'Settings', exact: true })).toBeVisible();
  });
  await And('it is not in safe mode', () => expect(page.getByText(/Safe mode:/)).toHaveCount(0));
});
