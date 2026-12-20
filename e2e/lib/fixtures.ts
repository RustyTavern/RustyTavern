// SPDX-License-Identifier: AGPL-3.0-or-later

// Shared setup for spec files: a scratch SillyTavern folder, a data folder
// imported from it, and a running server.

import { join } from 'node:path';
import { Api } from './api.ts';
import { type Seeded, type SeedOptions, seedStFolder } from './seed.ts';
import { type Server, type StartOptions, cli, scratch, startServer } from './server.ts';

export interface Env {
  st: string;
  seeded: Seeded;
  dataDir: string;
  importOutput: string;
  server: Server;
  api: Api;
}

/**
 * Seeds a SillyTavern folder, imports it and starts a server on it. With
 * `password`, the `default` account gets that password first, which the
 * server needs before it listens beyond localhost or trusts a proxy.
 */
export async function seededServer(
  label: string,
  seed: SeedOptions = {},
  start: Partial<StartOptions> & { password?: string } = {},
): Promise<Env> {
  const st = join(scratch(`${label}-st`), 'default-user');
  const seeded = seedStFolder(st, seed);
  const dataDir = scratch(`${label}-data`);
  const imp = cli(dataDir, ['import-st', st]);
  if (imp.status !== 0) throw new Error(`import-st failed:\n${imp.stdout}\n${imp.stderr}`);
  if (start.password) {
    const pw = cli(dataDir, ['user', 'passwd', 'default'], `${start.password}\n`);
    if (pw.status !== 0) throw new Error(`user passwd failed:\n${pw.stdout}\n${pw.stderr}`);
  }
  const server = await startServer({ dataDir, ...start });
  return { st, seeded, dataDir, importOutput: imp.stdout, server, api: new Api(server.url) };
}
