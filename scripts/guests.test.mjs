// SPDX-License-Identifier: AGPL-3.0-or-later

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { sources } from './guests.mjs';

for (const [folder, file] of [
  ['sdk/server/examples/story-clock', 'server.wasm'],
  ['crates/rt-ext/tests/guest', 'guest.wasm'],
]) {
  test(`${folder}/${file} was built from what is next to it`, () => {
    const built = readFileSync(new URL(`../${folder}/${file}.sources`, import.meta.url), 'utf8').trim();
    assert.equal(built, sources(folder), 'run scripts/build-guests and commit the result');
  });
}
