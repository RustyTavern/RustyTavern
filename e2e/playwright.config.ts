// SPDX-License-Identifier: AGPL-3.0-or-later

import { defineConfig, devices } from '@playwright/test';

// Every spec file starts its own server on its own scratch data folder
// (lib/fixtures.ts), so files run side by side. Tests inside one file share
// that server and run in order.
export default defineConfig({
  testDir: 'tests',
  fullyParallel: false,
  workers: process.env.CI ? 4 : undefined,
  forbidOnly: !!process.env.CI,
  retries: 0,
  timeout: 60_000,
  expect: { timeout: 10_000 },
  reporter: process.env.CI ? [['list'], ['github']] : 'list',
  use: {
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
  },
  projects: [
    { name: 'desktop', use: { ...devices['Desktop Chrome'], viewport: { width: 1280, height: 800 } } },
    // Layout checks also run at a phone's width (390 px).
    {
      name: 'phone',
      testMatch: [/shell\.spec\.ts/, /split-view\.spec\.ts/, /avatars\.spec\.ts/, /formatting\.spec\.ts/, /presets\.spec\.ts/, /expand-box\.spec\.ts/, /swipe\.spec\.ts/, /phone-layout\.spec\.ts/, /chat-delete\.spec\.ts/, /resume\.spec\.ts/, /dialog-click-outside\.spec\.ts/, /select\.spec\.ts/, /generation-help\.spec\.ts/, /summary-panel\.spec\.ts/],
      use: { ...devices['iPhone 13'], browserName: 'chromium', defaultBrowserType: 'chromium' },
    },
  ],
});
