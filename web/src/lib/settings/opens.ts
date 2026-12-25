// SPDX-License-Identifier: AGPL-3.0-or-later
// Click handlers for a button that opens a settings page. A middle-click
// arrives as `auxclick`, so both are needed to open the page in its own tab.

import { app } from '../app.svelte';
import type { PageId } from './pages';

export function opens(page: PageId, setting?: string): { onclick: (e: MouseEvent) => void; onauxclick: (e: MouseEvent) => void } {
  return {
    onclick: (e) => void app.openSettingsPage(page, e, setting),
    onauxclick: (e) => {
      if (e.button === 1) void app.openSettingsPage(page, e, setting);
    },
  };
}
