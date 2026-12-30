// SPDX-License-Identifier: AGPL-3.0-or-later

// lib/walker.ts, which presses every button (#1107), on a page of its own.

import { expect, test } from '@playwright/test';
import { click } from '../lib/walker.ts';

test('a button that is gone before it is pressed is not waited for', async ({ page }) => {
  // "Queue (1)" in a chat goes away when the reply ends (#1133).
  await page.setContent('<button data-walk="0">Queue (1)</button>');
  await page.locator('button').evaluate((b) => b.remove());
  const outcome = await Promise.race([
    click(page, 0).then(() => 'pressed', () => 'gave up'),
    new Promise((ok) => setTimeout(() => ok('still waiting'), 10_000)),
  ]);
  expect(outcome).toBe('gave up');
});
