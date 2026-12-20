// SPDX-License-Identifier: AGPL-3.0-or-later
// Rewrites web/src/lib/i18n/hardcoded-baseline.json from the current source.
// Run it after moving strings into the catalog, never to let new ones in.
import { startVitest } from 'vitest/node';

process.env.RT_I18N_BLESS = '1';
const vitest = await startVitest('test', ['src/lib/i18n/hardcoded.test.ts'], { run: true, watch: false });
await vitest?.close();
