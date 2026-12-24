// SPDX-License-Identifier: AGPL-3.0-or-later
// The desktop window opens the app with `?window=<engine>`, so the page knows
// it is inside the window and which engine drew it. A browser has no such
// parameter.

export type WindowEngine = 'servo' | 'system';

export function engineFrom(search: string): WindowEngine | null {
  const v = new URLSearchParams(search).get('window');
  return v === 'servo' || v === 'system' ? v : null;
}

/** The engine drawing this page, or null in a browser. */
export const windowEngine: WindowEngine | null = typeof location === 'undefined' ? null : engineFrom(location.search);

/** A window on another computer says only `remote`: the engine setting here
    belongs to the computer this server runs on. */
export const remoteFrom = (search: string): boolean => new URLSearchParams(search).get('window') === 'remote';

export const showsRemote = typeof location !== 'undefined' && remoteFrom(location.search);

/** The desktop window catches this link and asks which server to use. */
export const CHOOSE_SERVER = 'rustytavern:choose-server';
