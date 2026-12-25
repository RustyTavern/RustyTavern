// SPDX-License-Identifier: AGPL-3.0-or-later
// The tab model, same rules as crates/rt-client/src/tabs.rs: a tab is a view,
// opening something already open focuses it, closing the front tab returns
// to the one used before it. On wide screens a second tab can be docked in a
// side pane (ARCHITECTURE.md 13.1): `active` is the main pane's tab, `side`
// the side pane's, never the same tab; tab actions act on the focused pane.

import type { Pane, TabSet, TabTarget } from './api/types';

export function tabKey(t: TabTarget): string {
  if (t.kind === 'extension') return `extension:${t.extension}/${t.panel}`;
  // The same creator however the card spells it.
  if (t.kind === 'creator') return `creator:${t.name.trim().toLowerCase()}`;
  return t.kind === 'chat' || t.kind === 'character' ? `${t.kind}:${t.id}` : t.kind;
}

const SETTINGS_PAGES = new Set<TabTarget['kind']>([
  'connections',
  'endpoints',
  'generation',
  'tools',
  'presets',
  'prompt_format',
  'world_info',
  'memory',
  'summaries',
  'personas',
  'regex',
  'search',
  'cleanup',
  'admin',
  'devices',
  'copy',
  'appearance',
  'extensions',
]);

/** Pages reached from the Settings page: they open beside the front tab and reuse the side pane. */
export function isSettingsPage(t: TabTarget): boolean {
  return SETTINGS_PAGES.has(t.kind);
}

export function emptyTabs(): TabSet {
  return { tabs: [], active: null, history: [], side: null, focused: 'main' };
}

/** Fills in what a tab set saved before split view lacks, and drops a broken side pane. */
export function normalize(s: TabSet): TabSet {
  s.side ??= null;
  s.focused ??= 'main';
  if (s.side !== null && (s.side === s.active || s.active === null || !s.tabs[s.side])) s.side = null;
  if (s.side === null) s.focused = 'main';
  return s;
}

export function activeTarget(s: TabSet): TabTarget | undefined {
  return s.active === null ? undefined : s.tabs[s.active];
}

export function sideTarget(s: TabSet): TabTarget | undefined {
  return s.side === null ? undefined : s.tabs[s.side];
}

/** The index of the focused pane's tab. */
export function focusedIndex(s: TabSet): number | null {
  return s.focused === 'side' && s.side !== null ? s.side : s.active;
}

export function focusedTarget(s: TabSet): TabTarget | undefined {
  const i = focusedIndex(s);
  return i === null ? undefined : s.tabs[i];
}

function position(s: TabSet, key: string): number {
  return s.tabs.findIndex((t) => tabKey(t) === key);
}

function findOrInsert(s: TabSet, target: TabTarget): number {
  const i = position(s, tabKey(target));
  if (i >= 0) return i;
  const f = focusedIndex(s);
  const at = f === null ? s.tabs.length : f + 1;
  s.tabs.splice(at, 0, target);
  if (s.active !== null && s.active >= at) s.active += 1;
  if (s.side !== null && s.side >= at) s.side += 1;
  return at;
}

function touch(s: TabSet, idx: number): void {
  const t = s.tabs[idx];
  if (!t) return;
  const key = tabKey(t);
  s.history = s.history.filter((k) => k !== key);
  s.history.push(key);
}

/** Shows a tab in the focused pane; a tab already in the other pane takes the focus there instead. */
export function focus(s: TabSet, idx: number): void {
  if (!s.tabs[idx]) return;
  touch(s, idx);
  if (s.side === idx) {
    s.focused = 'side';
  } else if (s.active === idx || s.side === null) {
    s.active = idx;
    s.focused = 'main';
  } else if (s.focused === 'side') {
    s.side = idx;
  } else {
    s.active = idx;
  }
}

/** Moves the focus to a pane without changing what it shows. */
export function focusPane(s: TabSet, pane: Pane): void {
  const idx = pane === 'main' ? s.active : s.side;
  if (idx === null) return;
  s.focused = pane;
  touch(s, idx);
}

export function open(s: TabSet, target: TabTarget): number {
  const idx = findOrInsert(s, target);
  focus(s, idx);
  return idx;
}

/** The tab used most recently that is in neither pane slot excluded. */
function previous(s: TabSet, besides: number | null): number | null {
  for (let h = s.history.length - 1; h >= 0; h--) {
    const i = position(s, s.history[h]!);
    if (i >= 0 && i !== s.side && i !== besides) return i;
  }
  for (let i = 0; i < s.tabs.length; i++) if (i !== s.side && i !== besides) return i;
  return null;
}

/** Docks an open tab in the side pane and focuses it. A lone tab stays in the main pane. */
export function dock(s: TabSet, idx: number): void {
  if (!s.tabs[idx]) return;
  if (s.active === idx) {
    const p = previous(s, idx);
    if (p === null) return focus(s, idx);
    s.active = p;
  }
  if (s.active === null) return focus(s, idx);
  s.side = idx;
  s.focused = 'side';
  touch(s, idx);
}

export function openBeside(s: TabSet, target: TabTarget): number {
  const idx = findOrInsert(s, target);
  dock(s, idx);
  return idx;
}

/** Opens `target` in the main pane and focuses it, leaving the side pane as it is. */
export function openMain(s: TabSet, target: TabTarget): number {
  const idx = findOrInsert(s, target);
  if (s.side === idx) swap(s);
  else s.active = idx;
  s.focused = 'main';
  touch(s, idx);
  return idx;
}

/** Puts `target` in the pane of the tab at `idx` and closes that tab, so the pane is reused. */
export function replace(s: TabSet, idx: number, target: TabTarget): number {
  const old = s.tabs[idx];
  if (!old) return open(s, target);
  const pane: Pane = s.side === idx ? 'side' : 'main';
  if (tabKey(old) === tabKey(target)) {
    focusPane(s, pane);
    return idx;
  }
  if (position(s, tabKey(target)) >= 0) {
    close(s, idx);
    return pane === 'side' ? openBeside(s, target) : openMain(s, target);
  }
  s.tabs[idx] = target;
  const k = tabKey(old);
  s.history = s.history.filter((x) => x !== k);
  s.focused = pane;
  touch(s, idx);
  return idx;
}

/** Returns the side pane's tab to the tab bar as a normal tab. */
export function undock(s: TabSet): void {
  s.side = null;
  s.focused = 'main';
}

/** Exchanges the tabs of the two panes; the focus follows its tab. */
export function swap(s: TabSet): void {
  if (s.side === null) return;
  [s.active, s.side] = [s.side, s.active];
  s.focused = s.focused === 'main' ? 'side' : 'main';
}

export function close(s: TabSet, idx: number): void {
  const t = s.tabs[idx];
  if (!t) return;
  const wasMain = s.active === idx;
  const wasSide = s.side === idx;
  const nextMain = wasMain ? previous(s, idx) : s.active;
  s.tabs.splice(idx, 1);
  const key = tabKey(t);
  s.history = s.history.filter((k) => k !== key);
  const shift = (i: number) => (i > idx ? i - 1 : i);
  if (wasSide) {
    s.side = null;
    s.focused = 'main';
  }
  s.side = s.side === null ? null : shift(s.side);
  s.active = nextMain === null ? null : shift(nextMain);
  if (s.tabs.length === 0) {
    s.active = null;
    s.side = null;
    s.focused = 'main';
    return;
  }
  if (s.active === null) {
    // Only the side pane's tab is left: it becomes the main tab.
    s.active = s.side ?? 0;
    s.side = null;
    s.focused = 'main';
  }
  if (wasMain || wasSide) {
    const f = focusedIndex(s);
    if (f !== null) touch(s, f);
  }
}

/** Index of the tab `step` places from the focused one, wrapping around the ends. */
export function neighbour(s: TabSet, step: number): number | undefined {
  const n = s.tabs.length;
  const f = focusedIndex(s);
  if (!n || f === null) return undefined;
  return (((f + step) % n) + n) % n;
}

export function reorder(s: TabSet, from: number, to: number): void {
  if (from === to || from < 0 || to < 0 || from >= s.tabs.length || to >= s.tabs.length) return;
  const front = activeTarget(s);
  const beside = sideTarget(s);
  const [t] = s.tabs.splice(from, 1);
  if (t) s.tabs.splice(to, 0, t);
  if (front) s.active = position(s, tabKey(front));
  s.side = beside ? position(s, tabKey(beside)) : null;
}

export function retainChats(s: TabSet, exists: (id: number) => boolean): void {
  retain(s, (t) => t.kind !== 'chat' || exists(t.id));
}

/** Closes every tab `keep` rejects. */
export function retain(s: TabSet, keep: (t: TabTarget) => boolean): void {
  let i = 0;
  while (i < s.tabs.length) {
    const t = s.tabs[i];
    if (t && !keep(t)) close(s, i);
    else i++;
  }
}
