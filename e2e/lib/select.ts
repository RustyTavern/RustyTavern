// SPDX-License-Identifier: AGPL-3.0-or-later

// Drives the page's own dropdown (web/src/components/ui/Select.svelte): open
// it, then click one option, as a person would.

import type { Locator } from '@playwright/test';

async function open(box: Locator): Promise<Locator> {
  await box.click();
  const id = await box.getAttribute('aria-controls');
  return box.page().locator(`[id="${id}"]`);
}

/** Opens the dropdown and picks the option with this exact label. */
export async function choose(box: Locator, label: string): Promise<void> {
  const list = await open(box);
  await list.getByRole('option', { name: label, exact: true }).click();
}

/** Opens the dropdown and picks the option at this position. */
export async function chooseIndex(box: Locator, index: number): Promise<void> {
  const list = await open(box);
  await list.getByRole('option').nth(index).click();
}
