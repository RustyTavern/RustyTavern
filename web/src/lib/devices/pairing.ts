// SPDX-License-Identifier: AGPL-3.0-or-later
// Pairing a phone by QR code (OPS-12): the link the QR code holds, which
// address to put in it, and what to call the device that opens it.

import { encode } from 'uqr';
import type { Reach } from '../api/types';

const PAIR_HASH = /^#\/pair\/([0-9a-f]{16,128})$/i;

/** The link a phone opens. The code is in the fragment, which browsers do not send, so it stays out of server and proxy logs. */
export function pairLink(origin: string, code: string): string {
  return `${origin.trim().replace(/\/+$/, '')}/#/pair/${code}`;
}

/** The pairing code in this page's address, if it was opened from a pairing link. */
export function pairCodeFromHash(hash: string): string | null {
  return PAIR_HASH.exec(hash)?.[1] ?? null;
}

export function isLoopbackHost(hostname: string): boolean {
  const h = hostname.toLowerCase().replace(/^\[|\]$/g, '');
  return h === 'localhost' || h.endsWith('.localhost') || h === '::1' || /^127(\.\d{1,3}){3}$/.test(h);
}

/**
 * The address to put in the QR code, or null when there is none a phone
 * could reach. The address this page was opened with wins when it is not
 * localhost: it is known to work, also behind a proxy, Tailscale or Docker,
 * where the server cannot see its own outside address.
 */
export function pairOrigin(page: { origin: string; hostname: string }, reach: Reach): string | null {
  if (!isLoopbackHost(page.hostname)) return page.origin;
  if (reach.loopback_only) return null;
  return reach.origins[0] ?? null;
}

/** Whether `text` is an http(s) address a phone could be sent to. */
export function usableOrigin(text: string): boolean {
  try {
    const u = new URL(text.trim());
    return (u.protocol === 'http:' || u.protocol === 'https:') && !isLoopbackHost(u.hostname);
  } catch {
    return false;
  }
}

/** A name for this device in the paired devices list, from its user agent. */
export function deviceLabel(ua: string): string {
  // iPadOS reports itself as a Mac; touch support is checked by the caller where it matters.
  const device = /iPhone/.test(ua)
    ? 'iPhone'
    : /iPad/.test(ua)
      ? 'iPad'
      : /Android/.test(ua)
        ? /Mobile/.test(ua)
          ? 'Android phone'
          : 'Android tablet'
        : /Windows/.test(ua)
          ? 'Windows computer'
          : /Macintosh|Mac OS X/.test(ua)
            ? 'Mac'
            : /CrOS/.test(ua)
              ? 'Chromebook'
              : /Linux/.test(ua)
                ? 'Linux computer'
                : 'Device';
  const browser = /Firefox\/|FxiOS\//.test(ua)
    ? 'Firefox'
    : /Edg(e|A|iOS)?\//.test(ua)
      ? 'Edge'
      : /SamsungBrowser\//.test(ua)
        ? 'Samsung Internet'
        : /Chrome\/|CriOS\//.test(ua)
          ? 'Chrome'
          : /Safari\//.test(ua)
            ? 'Safari'
            : '';
  return browser ? `${device} (${browser})` : device;
}

export interface QrShape {
  /** Modules per side, quiet zone included. */
  size: number;
  /** SVG path data for the dark modules, one unit per module. */
  path: string;
}

/** The QR code for `text` as one SVG path. Medium error correction: a phone reads it off a screen, not a worn print. */
export function qrShape(text: string): QrShape {
  const { data, size } = encode(text, { ecc: 'M', border: 4 });
  let path = '';
  data.forEach((row, y) => {
    for (let x = 0; x < row.length; x++) {
      if (!row[x]) continue;
      // Join a run of dark modules into one rectangle.
      let end = x;
      while (row[end + 1]) end++;
      path += `M${x} ${y}h${end - x + 1}v1h-${end - x + 1}z`;
      x = end;
    }
  });
  return { size, path };
}

/** "4:05" for a countdown. */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}
