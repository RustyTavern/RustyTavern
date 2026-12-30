// SPDX-License-Identifier: AGPL-3.0-or-later

// Presses every button (tests/every-button.spec.ts), on several servers at
// once. It has a config of its own so that it never runs beside the other
// files and slows them past their timeouts, and so that `npm test -- <file>`
// still picks files.

import { defineConfig, devices } from '@playwright/test';

export default defineConfig({
  testDir: 'tests',
  testMatch: 'every-button.spec.ts',
  forbidOnly: !!process.env.CI,
  reporter: process.env.CI ? [['list'], ['github']] : 'list',
  projects: [{ name: 'walk', use: { ...devices['Desktop Chrome'] } }],
});
