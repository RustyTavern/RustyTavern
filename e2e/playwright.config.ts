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
    // Presses every button, on several servers at once. `npm test` runs it
    // after the others, so that it does not slow them past their timeouts.
    { name: 'walk', testMatch: 'every-button.spec.ts', use: { ...devices['Desktop Chrome'] } },
    { name: 'desktop', testIgnore: 'every-button.spec.ts', use: { ...devices['Desktop Chrome'], viewport: { width: 1280, height: 800 } } },
    // Tests tagged `@phone` also run at a phone's width (390 px):
    // test('name', { tag: '@phone' }, ...). Tests in one file share a server
    // and run in order, so tag every test in the file.
    {
      name: 'phone',
      testIgnore: 'every-button.spec.ts',
      grep: /@phone/,
      use: { ...devices['iPhone 13'], browserName: 'chromium', defaultBrowserType: 'chromium' },
    },
  ],
});
