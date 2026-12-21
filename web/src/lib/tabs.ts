// SPDX-License-Identifier: AGPL-3.0-or-later
// The tab model, same rules as crates/rt-client/src/tabs.rs: a tab is a view,
// opening something already open focuses it, closing the front tab returns
// to the one used before it.

import type { TabSet, TabTarget } from './api/types';

export function tabKey(t: TabTarget): string {
  return t.kind === 'chat' || t.kind === 'character' ? `${t.kind}:${t.id}` : t.kind;
}

export function emptyTabs(): TabSet {
  return { tabs: [], active: null, history: [] };
}

export function activeTarget(s: TabSet): TabTarget | undefined {
  return s.active === null ? undefined : s.tabs[s.active];
}

export function focus(s: TabSet, idx: number): void {
  const t = s.tabs[idx];
  if (!t) return;
  const key = tabKey(t);
  s.history = s.history.filter((k) => k !== key);
  s.history.push(key);
  s.active = idx;
}

export function open(s: TabSet, target: TabTarget): number {
  const key = tabKey(target);
  let idx = s.tabs.findIndex((t) => tabKey(t) === key);
  if (idx < 0) {
    idx = s.active === null ? s.tabs.length : s.active + 1;
    s.tabs.splice(idx, 0, target);
  }
  focus(s, idx);
  return idx;
}

export function close(s: TabSet, idx: number): void {
  const t = s.tabs[idx];
  if (!t) return;
  s.tabs.splice(idx, 1);
  const key = tabKey(t);
  s.history = s.history.filter((k) => k !== key);
  if (s.tabs.length === 0) {
    s.active = null;
    return;
  }
  if (s.active === idx) {
    const last = s.history[s.history.length - 1];
    let back = last === undefined ? -1 : s.tabs.findIndex((x) => tabKey(x) === last);
    if (back < 0) back = Math.min(idx, s.tabs.length - 1);
    focus(s, back);
  } else if (s.active !== null && s.active > idx) {
    s.active -= 1;
  }
}

/** Index of the tab `step` places from the front one, wrapping around the ends. */
export function neighbour(s: TabSet, step: number): number | undefined {
  const n = s.tabs.length;
  if (!n || s.active === null) return undefined;
  return (((s.active + step) % n) + n) % n;
}

export function reorder(s: TabSet, from: number, to: number): void {
  if (from === to || from < 0 || to < 0 || from >= s.tabs.length || to >= s.tabs.length) return;
  const front = activeTarget(s);
  const [t] = s.tabs.splice(from, 1);
  if (t) s.tabs.splice(to, 0, t);
  if (front) s.active = s.tabs.findIndex((x) => tabKey(x) === tabKey(front));
}

export function retainChats(s: TabSet, exists: (id: number) => boolean): void {
  let i = 0;
  while (i < s.tabs.length) {
    const t = s.tabs[i];
    if (t && t.kind === 'chat' && !exists(t.id)) close(s, i);
    else i++;
  }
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
