// SPDX-License-Identifier: AGPL-3.0-or-later

// Cross-engine matrix from results/<engine>.json: one line per test and
// mode, one column per engine. Writes results/matrix.md.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const dir = path.join(path.dirname(fileURLToPath(import.meta.url)), 'results');
const engines = (process.argv.slice(2).length ? process.argv.slice(2) : ['chromium', 'webkitgtk', 'servo']).filter((e) => fs.existsSync(path.join(dir, `${e}.json`)));
const data = Object.fromEntries(engines.map((e) => [e, JSON.parse(fs.readFileSync(path.join(dir, `${e}.json`), 'utf8'))]));
const keys = [];
for (const e of engines) for (const r of data[e].rows) { const k = `${r.mode}|${r.test}`; if (!keys.includes(k)) keys.push(k); }
const cell = (e, k) => { const r = data[e].rows.find((x) => `${x.mode}|${x.test}` === k); if (r) return r.verdict;
  const boot = data[e].rows.find((x) => `${x.mode}|${x.test}` === `${k.split('|')[0]}|boot`);
  return boot ? boot.verdict : 'missing';
};
let md = `| Mode | Test | ${engines.join(' | ')} |\n|---|---|${engines.map(() => '---').join('|')}|\n`;
for (const k of keys) { const [m, t] = k.split('|'); md += `| ${m} | ${t} | ${engines.map((e) => cell(e, k)).join(' | ')} |\n`; }
md += `\nEngines:\n${engines.map((e) => `- ${e}: ${data[e].ua}`).join('\n')}\n`;
fs.writeFileSync(path.join(dir, 'matrix.md'), md);
console.log(md);
