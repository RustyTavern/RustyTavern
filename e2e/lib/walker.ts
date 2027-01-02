// SPDX-License-Identifier: AGPL-3.0-or-later

// Presses every button the app shows. It starts at the front page, presses
// each button once, and follows whatever new buttons a press brings up, so a
// new button is covered without a test being written for it.

import { cpSync, rmSync } from 'node:fs';
import type { Browser, BrowserContextOptions, Page } from '@playwright/test';
import { type Server, scratch, startServer, type StartOptions } from './server.ts';

/** Things a person presses. Links within the app count: they open pages too. */
const PRESSABLE = [
  'button',
  'summary',
  'input[type="button"]',
  'input[type="submit"]',
  'input[type="reset"]',
  '[role="button"]',
  '[role="menuitem"]',
  '[role="menuitemcheckbox"]',
  '[role="menuitemradio"]',
  '[role="option"]',
  '[role="switch"]',
  '[role="tab"]',
  'a[href^="#"]',
].join(',');

/** Longer than any press takes, its way there included. */
const PRESS_MS = 45_000;

export interface LeftOut {
  name: RegExp;
  reason: string;
}

export interface Found {
  /** What makes two buttons the same button. */
  key: string;
  /** What a person would call it. */
  name: string;
}

export interface Failure {
  button: string;
  /** The presses that lead to it, from the front page. */
  path: string[];
  problem: string;
}

export interface Walk {
  pressed: string[];
  /** Buttons seen once and gone when the same presses were made again. */
  lost: string[];
  left: string[];
  failures: Failure[];
}

export interface WalkOptions {
  browser: Browser;
  context: BrowserContextOptions;
  /** A seeded data folder. It is never used itself: each lane gets copies. */
  pristine: string;
  server: Omit<StartOptions, 'dataDir' | 'port'>;
  leftOut: LeftOut[];
  /** Presses made at the same time, each on a server of its own. */
  lanes?: number;
  /** A stop for a walk that keeps finding "new" buttons. */
  limit?: number;
}

/**
 * The pressable things on screen that can be reached now: enabled, shown and
 * not behind a dialog. Two that differ only in which row they are in (the
 * names and numbers) count as one.
 */
export async function find(page: Page, mark: boolean): Promise<Found[]> {
  return page.evaluate(
    ({ selector, mark }) => {
      const tidy = (s: string) => s.replace(/\s+/g, ' ').trim();
      // The walk presses copy buttons, so it also copies its own copies. Those
      // would be new names for ever: "X copy copy" counts as "X copy".
      // A chat shows a time today and a date later, in the browser's format: all one "when".
      const months = '(?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\\.?';
      const when = new RegExp(`\\d{1,4}[/.\\-]\\d{1,2}[/.\\-]\\d{1,4}|\\d{1,2}:\\d{2}(?::\\d{2})?(?:\\s?[ap]\\.?m\\.?)?|\\d{1,2}\\s${months}(?:\\s\\d{2,4})?|${months}\\s\\d{1,2}(?:,?\\s\\d{2,4})?`, 'gi');
      const general = (s: string) => tidy(s).replace(when, 'WHEN').replace(/Seed \d+/g, 'Seed #').replace(/\d+/g, '#').replace(/( copy)+(?![\w'])/g, ' copy').slice(0, 60);
      const modals = [...document.querySelectorAll('[aria-modal="true"], dialog[open], .backdrop')].filter((e) => e.getClientRects().length);
      const top = modals.at(-1);
      const found: { key: string; name: string }[] = [];
      for (const el of document.querySelectorAll<HTMLElement>(selector)) {
        el.removeAttribute('data-walk');
        if ((el as HTMLButtonElement).disabled || el.getAttribute('aria-disabled') === 'true') continue;
        if (el.closest('[inert]') || !el.checkVisibility({ visibilityProperty: true })) continue;
        if (top && !top.contains(el)) continue;
        const box = el.getBoundingClientRect();
        if (box.width < 2 || box.height < 2) continue;
        const name = tidy(el.getAttribute('aria-label') || el.textContent || (el as HTMLInputElement).labels?.[0]?.textContent || el.getAttribute('title') || (el as HTMLInputElement).value || '');
        // Which component it is in: tags and Svelte's per-component classes,
        // without positions, so every row of a list looks the same.
        const where: string[] = [];
        for (let e: Element | null = el; e && e !== document.body; e = e.parentElement) {
          const own = [...e.classList].filter((c) => c.startsWith('svelte-'));
          where.push([e.tagName.toLowerCase(), ...own, e.getAttribute('data-setting') ?? ''].join('.'));
        }
        const heading = top?.querySelector('h1, h2, h3, p')?.textContent ?? '';
        // In a row of a list, the row's own title is not part of what the button does.
        const title = tidy(el.closest<HTMLElement>('li, tr')?.innerText.split('\n')[0] ?? '');
        let does = title && name !== title && name.includes(title) ? name.replace(title, '*') : name;
        // The choices in a list are values of one control: the first two stand for all.
        if (el.getAttribute('role') === 'option') {
          does = `choice ${Math.min([...(el.parentElement?.querySelectorAll(':scope > [role="option"]') ?? [])].indexOf(el), 1)}`;
        }
        const key = [general(does), general(heading), where.join('<')].join('|');
        if (mark) el.setAttribute('data-walk', String(found.length));
        found.push({ key, name: name || `unnamed ${el.tagName.toLowerCase()}.${el.className}` });
      }
      return found;
    },
    { selector: PRESSABLE, mark },
  );
}

interface Watched {
  page: Page;
  problems: string[];
  /** A request that may have changed something on the server. */
  wrote: boolean;
  quiet(): Promise<void>;
  close(): Promise<void>;
}

async function watch(browser: Browser, options: BrowserContextOptions): Promise<Watched> {
  const context = await browser.newContext(options);
  const page = await context.newPage();
  let open = 0;
  let last = Date.now();
  const w: Watched = {
    page,
    problems: [],
    wrote: false,
    async quiet() {
      const stop = Date.now() + 5000;
      // Two frames first, so a click has drawn and asked for what it needs.
      await page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok)))).catch(() => undefined);
      while (Date.now() < stop && (open > 0 || Date.now() - last < 80)) await page.waitForTimeout(25);
    },
    close: () => context.close(),
  };
  // The event stream and the worker that holds it never report that they
  // finished, so they do not count as waiting.
  const counts = (url: string) => !url.includes('/api/events') && !url.includes('events.worker');
  context.on('request', (r) => {
    if (r.method() !== 'GET' && r.method() !== 'HEAD') w.wrote = true;
    if (!counts(r.url())) return;
    open += 1;
    last = Date.now();
  });
  const done = (url: string) => {
    if (!counts(url)) return;
    open -= 1;
    last = Date.now();
  };
  context.on('requestfinished', (r) => done(r.url()));
  context.on('requestfailed', (r) => {
    done(r.url());
    // A server that drops a request answers nothing: no status says so.
    const why = r.failure()?.errorText ?? '';
    if (counts(r.url()) && !why.includes('ERR_ABORTED')) w.problems.push(`${r.method()} ${new URL(r.url()).pathname} got no answer: ${why}`);
  });
  context.on('response', (r) => {
    if (r.status() < 500) return;
    const what = `${r.request().method()} ${new URL(r.url()).pathname} answered ${r.status()}`;
    const at = w.problems.push(what) - 1;
    // What the server said, when it can still be read.
    void r.text().then((body) => w.problems[at] === what && (w.problems[at] = `${what}: ${body.slice(0, 200)}`), () => undefined);
  });
  context.on('weberror', (e) => w.problems.push(`page error: ${e.error().message}`));
  context.on('console', (m) => {
    if (m.type() !== 'error') return;
    // Chromium logs every refused request here. A 4xx is the server saying no,
    // which a button may be meant to show.
    if (/^Failed to load resource: the server responded with a status of 4\d\d/.test(m.text())) return;
    w.problems.push(`console error: ${m.text()}`);
  });
  // A button that opens a window or a file picker is done once it has.
  context.on('page', (p) => {
    if (p !== page) void p.close().catch(() => undefined);
  });
  page.on('filechooser', () => undefined);
  page.on('download', (d) => void d.cancel().catch(() => undefined));
  page.on('dialog', (d) => void d.dismiss().catch(() => undefined));
  return w;
}

export async function click(page: Page, index: number): Promise<void> {
  const el = page.locator(`[data-walk="${index}"]`);
  // A notice goes away by itself, so one in front of the button is not a fault.
  await el.evaluate((target) => {
    for (const toasts of document.querySelectorAll<HTMLElement>('.toasts')) {
      if (!toasts.contains(target)) toasts.style.display = 'none';
    }
    // Without a limit this waits forever for a button that is already gone.
  }, undefined, { timeout: 2000 });
  await el.click({ timeout: 2000 });
}

/** A server of a lane's own, put back to the seeded data after a write. */
async function lane(options: WalkOptions) {
  const dataDir = scratch('walk-lane');
  let server: Server | undefined;
  let port: number | undefined;
  return {
    async fresh(dirty: boolean): Promise<Server> {
      if (server && !dirty) return server;
      await server?.stop('SIGKILL');
      rmSync(dataDir, { recursive: true, force: true });
      cpSync(options.pristine, dataDir, { recursive: true });
      // The same port, so that the server's address stays one origin.
      server = await startServer({ ...options.server, dataDir, port });
      port = server.port;
      return server;
    },
    stop: () => server?.stop('SIGKILL'),
  };
}

export async function walk(options: WalkOptions): Promise<Walk> {
  const out: Walk = { pressed: [], lost: [], left: [], failures: [] };
  const seen = new Set<string>();
  const queue: { path: Found[] }[] = [];
  const limit = options.limit ?? 3000;
  let full = false;

  function add(path: Found[], found: Found[]) {
    for (const f of found) {
      if (seen.has(f.key)) continue;
      if (seen.size >= limit) {
        if (!full) out.failures.push({ button: f.name, path: path.map((p) => p.name), problem: `more than ${limit} buttons: the walk stopped adding them` });
        full = true;
        continue;
      }
      seen.add(f.key);
      const skip = options.leftOut.find((s) => s.name.test(f.name));
      if (skip) out.left.push(`${f.name}: ${skip.reason}`);
      else queue.push({ path: [...path, f] });
    }
  }

  const blank = (page: Page) => page.evaluate(() => !document.body.innerText.trim() && !document.querySelector('button, input, textarea, img, svg'));

  /**
   * Makes the presses of `path`. Says whether the server's data may have
   * changed. A button that freezes the page or takes the server down is named
   * like any other fault, and the walk goes on.
   */
  async function press(server: Server, path: Found[]): Promise<boolean> {
    const w = await watch(options.browser, options.context);
    const names = path.map((p) => p.name);
    const fail = (problem: string) => out.failures.push({ button: names.at(-1) ?? 'the front page', path: names, problem });
    let timer: NodeJS.Timeout | undefined;
    const late = new Promise<never>((_, no) => {
      timer = setTimeout(() => no(new Error(`no end after ${PRESS_MS} ms: the page may have frozen`)), PRESS_MS);
    });
    try {
      return await Promise.race([follow(w, server, path, names, fail), late]);
    } catch (e) {
      fail(`could not go on: ${String(e).split('\n')[0]}`);
      for (const p of new Set(w.problems)) fail(p);
      // Whatever state the server is in, the next press gets a new one.
      return true;
    } finally {
      clearTimeout(timer);
      await w.close();
    }
  }

  async function follow(w: Watched, server: Server, path: Found[], names: string[], fail: (problem: string) => void): Promise<boolean> {
    await w.page.goto(server.url);
    await w.page.locator(PRESSABLE).first().waitFor();
    await w.quiet();
    for (const [i, step] of path.entries()) {
      const target = i === path.length - 1;
      let index = (await find(w.page, true)).findIndex((f) => f.key === step.key);
      // Some buttons only come once something has loaded.
      for (let tries = 0; index < 0 && tries < 20; tries++) {
        await w.page.waitForTimeout(100);
        index = (await find(w.page, true)).findIndex((f) => f.key === step.key);
      }
      if (index < 0) {
        out.lost.push(names.slice(0, i + 1).join(' > '));
        return w.wrote;
      }
      w.problems.length = 0;
      try {
        await click(w.page, index);
      } catch (e) {
        const why = String(e).split('\n').filter((l) => l.trim());
        // A button can go while it is being aimed at, such as one that counts
        // the replies still waiting. One that is gone is not a dead button.
        if (target && (await w.page.locator(`[data-walk="${index}"]`).count()) > 0) fail(`could not be pressed: ${[why[0], ...why.slice(-6)].join(' ')}`);
        else out.lost.push(names.slice(0, i + 1).join(' > '));
        return w.wrote;
      }
      await w.quiet();
    }
    if (path.length) out.pressed.push(names.join(' > '));
    if (await blank(w.page)) fail('the page went blank');
    for (const p of new Set(w.problems)) fail(p);
    add(path, await find(w.page, false));
    return w.wrote;
  }

  let busy = 0;
  let done = 0;
  let told = 0;
  const run = async () => {
    const own = await lane(options);
    let dirty = true;
    try {
      // The first lane reads the front page; the others wait for its buttons.
      while (queue.length || busy) {
        const next = queue.shift();
        if (!next) {
          await new Promise((r) => setTimeout(r, 100));
          continue;
        }
        busy += 1;
        try {
          dirty = await press(await own.fresh(dirty), next.path);
          if (++done % 25 === 0) console.log(`${done} presses, ${queue.length} waiting, ${out.failures.length} failures, ${out.lost.length} lost`);
          for (const f of out.failures.slice(told)) console.log(`FAIL ${f.path.join(' > ')}: ${f.problem.slice(0, 300)}`);
          told = out.failures.length;
        } finally {
          busy -= 1;
        }
      }
    } finally {
      await own.stop();
    }
  };
  queue.push({ path: [] });
  await Promise.all(Array.from({ length: options.lanes ?? 4 }, run));
  return out;
}
