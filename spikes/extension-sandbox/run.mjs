// SPDX-License-Identifier: AGPL-3.0-or-later

// Runs the suite in one engine and prints verdicts.
//
//   node run.mjs chromium            Playwright's Chromium (headless)
//   node run.mjs webkitgtk           WebKitGTK through python3-gi (needs a display; use xvfb-run)
//   node run.mjs servo <servoshell>  Servo's shell, headless
//   node run.mjs cmd <program> [args]  any program that takes the URL as its last argument,
//                                      e.g. spikes/desktop-engine/host-wry (WebView2 on Windows)
//   node run.mjs url                 prints the address; open it in any engine (Safari, a phone...)
//
// The engine process is the one this script started, and only it is
// stopped, by its own handle.

import { spawn } from 'node:child_process';
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { startServers } from './server.mjs';
import { summarize, table } from './summarize.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const engine = process.argv[2] ?? 'chromium';
const label = process.env.LABEL ?? engine; // name for results/<label>.json
const resultsDir = path.join(here, 'results');
fs.mkdirSync(resultsDir, { recursive: true });
const run = `${label}-${Date.now().toString(36)}`;
const s = await startServers({ resultsDir });
const url = `${s.appUrl}/?run=${run}${process.env.MODES ? `&modes=${process.env.MODES}` : ''}`;
const final = new Promise((r) => (s.onFinal = r));

let child = null;
let browser = null;
if (engine === 'chromium') {
  // CommonJS resolution finds a globally installed Playwright too.
  const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT ?? 'playwright');
  browser = await chromium.launch();
  const page = await browser.newPage();
  page.on('console', (m) => process.env.VERBOSE && console.log('console:', m.text()));
  await page.goto(url);
} else if (engine === 'webkitgtk') {
  child = spawn(process.env.PYTHON ?? 'python3', ['-I', path.join(here, 'webkitgtk.py'), url], { stdio: 'inherit' });
} else if (engine === 'servo') {
  const bin = process.argv[3] ?? 'servoshell';
  child = spawn(bin, ['-z', url], { stdio: process.env.VERBOSE ? 'inherit' : 'ignore' });
} else if (engine === 'cmd') {
  child = spawn(process.argv[3], [...process.argv.slice(4), url], { stdio: 'inherit' });
} else {
  console.log(`open ${url}`);
}

const timeoutMs = Number(process.env.TIMEOUT_MS ?? 240000);
const exited = new Promise((r) => child?.on('exit', (code) => { console.log(`engine exited early (code ${code})`); setTimeout(() => r(null), 2000); }));
const out = await Promise.race([final, exited, new Promise((r) => setTimeout(() => r(null), timeoutMs))]);
if (browser) await browser.close();
if (child) child.kill();
let result = out;
if (!result) {
  // No final report: use whatever partial results and logs arrived.
  console.log('no final report before the timeout; summarizing partial results');
  const log = await (await fetch(`${s.appUrl}/api/canary-log?run=${run}`)).json();
  result = { run, timedOut: true, modes: [], ...log };
}
s.close();
const rows = summarize(result);
const summary = { engine: label, ua: result.ua, run, timedOut: !!result.timedOut, rows };
fs.writeFileSync(path.join(resultsDir, `${label}.json`), JSON.stringify(summary, null, 2));
console.log(`engine: ${label}\nua: ${result.ua}\n`);
console.log(table(rows));
const leaks = rows.filter((r) => r.verdict === 'LEAK' || r.verdict === 'DOS');
console.log(`\n${leaks.length} LEAK/DOS rows`);
