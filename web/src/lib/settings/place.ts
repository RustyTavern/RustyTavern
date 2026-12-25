// SPDX-License-Identifier: AGPL-3.0-or-later
// A settings page is shown inside Settings or in a tab of its own, and both
// can be open at once. This tells a page which one it is.

import { getContext, setContext } from 'svelte';

const INSIDE = Symbol('inside settings');

/** Called by Settings, for the pages it shows. */
export function holdsSettingsPages(): void {
  setContext(INSIDE, true);
}

export function insideSettings(): boolean {
  return getContext(INSIDE) === true;
}

/** The key for the guard of a page's unsaved changes. `own` is the key of its own tab. */
export function guardKey(own: string): string {
  return insideSettings() ? `settings/${own}` : own;
}
