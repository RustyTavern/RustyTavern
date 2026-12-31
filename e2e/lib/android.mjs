// SPDX-License-Identifier: AGPL-3.0-or-later

// Shared by the Android checks (android-smoke.mjs, android-app.mjs).

import { execFile, execFileSync } from 'node:child_process';
import { promisify } from 'node:util';
import { until } from './server.ts';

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

/** The computer that runs the emulator, seen from inside it. */
export const HOST = '10.0.2.2';

/**
 * Whether the emulator can open a TCP connection to this port of its host. Not
 * `shell`: the server it connects to may be in this process, which has to keep
 * running to hang up.
 */
export async function reachesHost(port) {
  try {
    // `-w` bounds the connect only, so `timeout` covers a server that never hangs up.
    await promisify(execFile)('adb', ['shell', `echo | timeout 10 nc -w 3 ${HOST} ${port}`]);
    return true;
  } catch {
    return false;
  }
}

/** Reboots the emulator and waits until it has started again, as root. */
async function reboot(slow) {
  const bootId = () => shell('cat /proc/sys/kernel/random/boot_id');
  const before = bootId();
  adb('reboot');
  await until(
    'the emulator to restart',
    () => shell('getprop sys.boot_completed') === '1' && bootId() !== before,
    300_000 * slow,
  );
  adb('root');
  adb('wait-for-device');
}

/** What we want to know when the emulator's network stays down. */
const networkState = () =>
  shell("ip addr; ip route show table all; dumpsys connectivity | grep -E 'NetworkAgentInfo|Active default' | head -20; dumpsys wifi | grep -iE '^Wi-Fi is|mNetworkInfo|SSID' | head -20");

/**
 * The emulator's network sometimes never comes up (#1067). Waits for it, then
 * restarts it, then reboots the emulator once, and says which one it took.
 * The caller must be `adb root`, and a reboot drops `adb forward` ports.
 */
export async function ensureReachesHost(port, slow = 1) {
  const steps = [
    ['waiting', () => {}],
    // AndroidWifi is the emulator's own access point. An image without a phone
    // service fails the data commands, which must not end the recovery.
    ['restarting the network', () => shell('svc wifi disable; svc data disable; sleep 2; svc wifi enable; svc data enable; cmd wifi connect-network AndroidWifi open; true')],
    ['rebooting the emulator', () => reboot(slow)],
  ];
  for (const [i, [what, recover]] of steps.entries()) {
    try {
      await recover();
      await until('the emulator to reach this computer', () => reachesHost(port), 30_000 * slow);
      if (i > 0) console.log(`network: up after ${what}`);
      return;
    } catch (e) {
      console.log(`network: still down after ${what}: ${e.message.split('\n')[0]}`);
    }
  }
  let state;
  try {
    state = networkState();
  } catch (e) {
    state = `could not be read: ${e.message}`;
  }
  throw new Error(`The phone cannot open a connection to ${HOST}:${port}: the emulator network is not up.\n${state}`);
}
