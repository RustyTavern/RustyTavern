// SPDX-License-Identifier: AGPL-3.0-or-later

// Shared by the Android checks (android-smoke.mjs, android-app.mjs).

import { execFileSync } from 'node:child_process';

/** Runs `adb` on the one connected device (or ANDROID_SERIAL). */
export const adb = (...args) => execFileSync('adb', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim();

export const shell = (command) => adb('shell', command);

export function check(ok, what) {
  if (!ok) throw new Error(`Failed: ${what}`);
  console.log(`ok: ${what}`);
}

/** Runs a clean-up step whose target may be gone already. */
export function quietly(step) {
  try {
    step();
  } catch {
    // Nothing left to clean up.
  }
}

export const deviceLine = () =>
  `Android ${shell('getprop ro.build.version.release')}, ${shell('getprop ro.product.cpu.abi')}, page size ${shell('getconf PAGE_SIZE')}`;
