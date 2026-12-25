// SPDX-License-Identifier: AGPL-3.0-or-later
// Getting to a settings page the way a person does: the Settings button, then
// the index.

import { expect, type Locator, type Page } from '@playwright/test';

export const settingsIndex = (page: Page): Locator => page.getByRole('navigation', { name: 'Settings pages' });

/** A page inside Settings, by its name in the index. */
export const settingsPage = (page: Page, name: string): Locator => page.getByRole('region', { name, exact: true }).filter({ visible: true });

/** The button of a page in the index. Extensions also says how many updates wait. */
export const indexRow = (page: Page, name: string): Locator => settingsIndex(page).getByRole('button', { name: new RegExp(`^${name}( |$)`) });

/** Presses Settings and, with a name, that page in the index. */
export async function openSettings(page: Page, name?: string): Promise<void> {
  await page.getByRole('button', { name: 'Settings', exact: true }).filter({ visible: true }).first().click();
  await expect(settingsIndex(page)).toBeVisible();
  if (!name) return;
  await indexRow(page, name).click();
  await expect(settingsPage(page, name)).toBeVisible();
}

/** The fold with this name on the open page, opened if it is closed. */
export async function openFold(page: Page, name: string): Promise<Locator> {
  const fold = page.locator('details').filter({ has: page.locator('summary', { hasText: name }), visible: true });
  if ((await fold.getAttribute('open')) === null) await fold.locator('summary').click();
  await expect(fold).toHaveAttribute('open');
  return fold;
}
