// SPDX-License-Identifier: AGPL-3.0-or-later
// Fails when user-visible text is written straight into a component instead
// of the catalog (docs/i18n.md, "Enforcement"). Files that predate the
// catalog are held at their count in hardcoded-baseline.json; the count may
// only go down. `npm run i18n:bless` rewrites the baseline.

import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, test } from 'vitest';
import { scanCalls, scanSvelte, scanTree } from './scan';

const here = dirname(fileURLToPath(import.meta.url));
const SRC = join(here, '..', '..');
const BASELINE = join(here, 'hardcoded-baseline.json');

describe('scanner', () => {
  test('finds text, labels and prose in expressions', () => {
    const src = [
      '<script>let open = false;</script>',
      '<h2>Branches</h2>',
      '<button aria-label="Next branch" class="icon nav">⟩</button>',
      '<input placeholder={open ? "Search chats" : "Search"} />',
      '<p>{n === 1 ? "one card" : "many cards"}</p>',
    ].join('\n');
    expect(scanSvelte('x.svelte', src).map((f) => f.text)).toEqual([
      'Branches',
      'Next branch',
      'Search chats',
      'Search',
      'one card',
      'many cards',
    ]);
  });

  test('leaves alone symbols, code, class names, keys and ignored lines', () => {
    const src = [
      '<script>import { t } from "./i18n";</script>',
      '<button class="icon nav" onclick={() => go("next")}>⟩ … ×</button>',
      '<p>{t("chat.branches.title")} {count}</p>',
      '<code>/send text</code> <kbd>Ctrl</kbd>',
      '<span>KoboldCpp</span><!-- i18n-ignore: product name -->',
      '{#if mode === "Ready now"}<br />{/if}',
    ].join('\n');
    expect(scanSvelte('x.svelte', src)).toEqual([]);
  });

  test('finds literals passed to toast, confirm and Error', () => {
    const src = [
      "app.toast('Saved.');",
      'if (confirm(`Delete ${n} chats?`)) go();',
      "throw new Error('Could not read the card');",
      "app.toast(t('common.error.network'));",
      "app.toast('Saved.'); // i18n-ignore: test",
    ].join('\n');
    expect(scanCalls('x.ts', src).map((f) => [f.line, f.text])).toEqual([
      [1, 'Saved.'],
      [2, 'Delete ${n} chats?'],
      [3, 'Could not read the card'],
    ]);
  });
});

test('no new hardcoded UI text (see docs/i18n.md)', () => {
  const found = scanTree(SRC);
  const counts = Object.fromEntries([...found].map(([f, list]) => [f, list.length]).sort());

  if (process.env.RT_I18N_BLESS) {
    writeFileSync(BASELINE, JSON.stringify(counts, null, 2) + '\n');
    return;
  }

  const baseline: Record<string, number> = existsSync(BASELINE) ? JSON.parse(readFileSync(BASELINE, 'utf8')) : {};
  const problems: string[] = [];
  for (const [file, list] of found) {
    const allowed = baseline[file] ?? 0;
    if (list.length > allowed) {
      const sample = list
        .slice(0, 5)
        .map((f) => `    ${file}:${f.line} "${f.text}"`)
        .join('\n');
      problems.push(
        `${file}: ${list.length} hardcoded strings, baseline allows ${allowed}. Move the new text into web/src/lib/i18n/en/ and use t().\n${sample}`,
      );
    }
  }
  for (const [file, allowed] of Object.entries(baseline)) {
    const now = found.get(file)?.length ?? 0;
    if (now < allowed) {
      problems.push(`${file}: down to ${now} from ${allowed}. Run \`npm run i18n:bless\` to lower the baseline.`);
    }
  }
  expect(problems, problems.join('\n')).toEqual([]);
});
