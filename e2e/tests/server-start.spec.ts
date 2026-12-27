// SPDX-License-Identifier: AGPL-3.0-or-later

// How the tests start a server: on a port it picks itself, or on the one a
// restart asks for (#968).

import { expect, test } from '@playwright/test';
import { type Server, cleanScratch, scratch, startServer } from '../lib/server.ts';

const running: Server[] = [];

async function start(port?: number): Promise<Server> {
  const server = await startServer({ dataDir: scratch('start'), port });
  running.push(server);
  return server;
}

test.afterEach(async () => {
  await Promise.all(running.splice(0).map((s) => s.stop()));
  cleanScratch();
});

test('servers started at once each get a port of their own', async () => {
  const servers = await Promise.all([start(), start(), start()]);
  expect(new Set(servers.map((s) => s.port)).size).toBe(3);
  for (const s of servers) expect(s.logs()).toContain(`addr=127.0.0.1:${s.port} `);
});

test('a start on a port that is taken fails and says so', async () => {
  const { port } = await start();
  await expect(start(port)).rejects.toThrow(`could not listen on 127.0.0.1:${port}; is another program using that port?`);
});
