// SPDX-License-Identifier: AGPL-3.0-or-later
// Browser tests against a real server on scratch data: `npm run e2e`.
// The server binary embeds web/dist, so build the web client and then the
// server (cargo build -p rt-server) before running them.
import { defineConfig, devices } from '@playwright/test';

const port = process.env.RT_E2E_PORT ?? '8810';

export default defineConfig({
  testDir: 'e2e',
  fullyParallel: false,
  workers: 1,
  reporter: 'list',
  use: { baseURL: `http://127.0.0.1:${port}`, trace: 'off' },
  projects: [
    { name: 'desktop', use: { viewport: { width: 1280, height: 800 } } },
    { name: 'phone', use: { ...devices['iPhone 13'], browserName: 'chromium', defaultBrowserType: 'chromium' } },
  ],
  webServer: {
    command: 'node e2e/server.mjs',
    url: `http://127.0.0.1:${port}/api/health`,
    reuseExistingServer: false,
    timeout: 60_000,
  },
});
