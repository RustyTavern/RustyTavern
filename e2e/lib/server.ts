// SPDX-License-Identifier: AGPL-3.0-or-later

// Starts and stops the real `rustytavern` binary on scratch data folders.

import { type ChildProcess, spawn, spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import https from 'node:https';
import http from 'node:http';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const exe = process.platform === 'win32' ? 'rustytavern.exe' : 'rustytavern';

/** The server binary: `RT_BIN`, or the debug build of this checkout. */
export function binary(): string {
  const path = resolve(process.env.RT_BIN ?? join(here, '..', '..', 'target', 'debug', exe));
  if (!existsSync(path)) {
    throw new Error(
      `No server binary at ${path}. Build it first (npm --prefix web run build, then cargo build -p rt-server), or set RT_BIN.`,
    );
  }
  return path;
}

const scratchDirs: string[] = [];

/** A new empty folder that `cleanScratch` removes. */
export function scratch(label: string): string {
  const dir = mkdtempSync(join(tmpdir(), `rt-e2e-${label}-`));
  scratchDirs.push(dir);
  return dir;
}

export function cleanScratch(): void {
  for (const dir of scratchDirs.splice(0)) {
    rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  }
}

export function freePort(): Promise<number> {
  return new Promise((ok, fail) => {
    const s = createServer();
    s.once('error', fail);
    s.listen(0, '127.0.0.1', () => {
      const { port } = s.address() as { port: number };
      s.close(() => ok(port));
    });
  });
}

export interface CliResult {
  status: number | null;
  stdout: string;
  stderr: string;
}

/** Where a program is started: what decides its data folder when none is given. */
export interface Place {
  cwd?: string;
  env?: Record<string, string>;
}

const folderFlag = (dataDir: string | undefined) => (dataDir === undefined ? [] : ['--data-dir', dataDir]);

/** Runs a `rustytavern` command (import-st, user passwd) to completion. */
export function cli(dataDir: string | undefined, args: string[], input?: string, place: Place = {}): CliResult {
  const r = spawnSync(binary(), [...folderFlag(dataDir), ...args], {
    input,
    encoding: 'utf8',
    cwd: place.cwd,
    env: { ...process.env, RUST_LOG: process.env.RUST_LOG ?? 'warn', ...place.env },
  });
  return { status: r.status, stdout: r.stdout ?? '', stderr: r.stderr ?? '' };
}

export interface StartOptions extends Place {
  /** Left out, the server picks its folder itself: give `cwd`, and a home folder in `env`. */
  dataDir?: string;
  /** Extra command line flags, such as `--safe-mode`. */
  args?: string[];
  /** Reuse a port (a restart that open pages should reconnect to). */
  port?: number;
  /** The certificate given as `--tls-cert`: check health over HTTPS and trust only this one. */
  tlsCert?: string;
  host?: string;
}

export interface Server {
  url: string;
  port: number;
  /** Empty when the server picked its folder itself. */
  dataDir: string;
  pid: number;
  /** Everything the server has logged so far. */
  logs(): string;
  /**
   * Stops this process (by its id) and waits for it to exit. SIGKILL is a
   * crash: the server gets no chance to record anything.
   */
  stop(signal?: NodeJS.Signals): Promise<void>;
}

function healthy(url: string, ca?: Buffer): Promise<boolean> {
  return new Promise((done) => {
    const get = url.startsWith('https') ? https.get : http.get;
    const req = get(`${url}/api/health`, { ca, timeout: 1000 }, (res) => {
      res.resume();
      done(res.statusCode === 200);
    });
    req.on('error', () => done(false));
    req.on('timeout', () => req.destroy());
  });
}

function exited(proc: ChildProcess): Promise<void> {
  return new Promise((done) => {
    if (proc.exitCode !== null || proc.signalCode !== null) return done();
    proc.once('exit', () => done());
  });
}

/** The port in the line a server logs once it has it. */
const LISTENING = /RustyTavern listening .*?addr=\S+:(\d+)\s/;

/**
 * Starts a headless server and waits until it answers. Without `port` the
 * server picks a free one itself and says which in its log: a port picked
 * here could be taken by another program before the server has it (#968).
 */
export async function startServer(options: StartOptions): Promise<Server> {
  const host = options.host ?? '127.0.0.1';
  const args = ['--headless', ...folderFlag(options.dataDir), '--host', host, '--port', String(options.port ?? 0), ...(options.args ?? [])];
  const proc = spawn(binary(), args, {
    cwd: options.cwd,
    env: { ...process.env, RUST_LOG: `${process.env.RUST_LOG ?? 'info'},rt_server::serve=info`, NO_COLOR: '1', ...options.env },
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  let log = '';
  proc.stdout!.on('data', (d) => (log += d));
  proc.stderr!.on('data', (d) => (log += d));

  const ca = options.tlsCert ? readFileSync(options.tlsCert) : undefined;
  const at = (port: number) => `${ca ? 'https' : 'http'}://127.0.0.1:${port}`;
  const stop = async (signal: NodeJS.Signals = 'SIGTERM') => {
    proc.kill(signal);
    await exited(proc);
  };
  const deadline = Date.now() + 30_000;
  for (;;) {
    if (proc.exitCode !== null) throw new Error(`The server exited with code ${proc.exitCode} before it answered:\n${log}`);
    // From this server's own log, so another one on the port is never taken for it.
    const port = Number(LISTENING.exec(log)?.[1]);
    if (port && (await healthy(at(port), ca))) {
      return { url: at(port), port, dataDir: options.dataDir ?? '', pid: proc.pid!, logs: () => log, stop };
    }
    if (Date.now() > deadline) {
      await stop();
      throw new Error(`The server did not answer within 30 seconds:\n${log}`);
    }
    await new Promise((r) => setTimeout(r, 50));
  }
}

/** Polls `check` until it returns something truthy. */
export async function until<T>(what: string, check: () => Promise<T | false | null | undefined> | T | false | null | undefined, timeoutMs = 20_000): Promise<T> {
  const deadline = Date.now() + timeoutMs;
  let last: unknown;
  for (;;) {
    try {
      const v = await check();
      if (v) return v;
      last = v;
    } catch (e) {
      last = e;
    }
    if (Date.now() > deadline) throw new Error(`Timed out after ${timeoutMs} ms waiting for ${what}. Last: ${String(last)}`);
    await new Promise((r) => setTimeout(r, 100));
  }
}
