// SPDX-License-Identifier: AGPL-3.0-or-later
// Where the builds write. RT_WEB_DIST lets a test build somewhere else, so it
// cannot replace the client in web/dist that a server build embeds.

import { join, resolve } from 'node:path';

export const distDir = process.env.RT_WEB_DIST ? resolve(process.env.RT_WEB_DIST) : join(import.meta.dirname, '..', 'dist');
