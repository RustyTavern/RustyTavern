// SPDX-License-Identifier: AGPL-3.0-or-later
// Answers about settings and the events of other tabs' changes reach the page
// in any order. While a request is on its way this keeps the changes heard, so
// its answer does not put an older value back (#929, #952). Revisions alone
// can't tell which is newer: they start again after a removal.

import type { Entry, SettingEvent } from '../api/types';

type Entries = Record<string, Entry>;

/** One request on its way, with the changes heard since it was sent. */
export class Asked {
  readonly heard: SettingEvent[] = [];

  /** The entries of a scope as they are now, from a loaded answer. */
  loaded(scope: string, answer: Entries): Entries {
    const entries = { ...answer };
    const removed = new Set<string>();
    for (const e of this.heard) {
      if (e.scope !== scope) continue;
      if (e.value === null) {
        delete entries[e.key];
        removed.add(e.key);
      } else if (removed.has(e.key) || e.rev > (entries[e.key]?.rev ?? 0)) entries[e.key] = { value: e.value, rev: e.rev } as Entry;
    }
    return entries;
  }

  /** Puts a saved value in `entries`, unless what they hold is as new or newer. */
  saved(scope: string, entries: Entries, key: string, value: unknown, rev: number): void {
    // Once the save's own event was heard, the entries have it and all that followed.
    if (this.heard.some((e) => e.scope === scope && e.key === key && e.rev === rev)) return;
    if (value === null) delete entries[key];
    else if (rev >= (entries[key]?.rev ?? 0)) entries[key] = { value, rev } as Entry;
  }
}

/** The settings requests one view has on their way. */
export class SettingRequests {
  private readonly open = new Set<Asked>();

  /** To be called with every change the view hears of. */
  hear(e: SettingEvent): void {
    for (const asked of this.open) asked.heard.push(e);
  }

  /** Runs `ask`, which sends a request and takes its answer. */
  async during<T>(ask: (asked: Asked) => Promise<T>): Promise<T> {
    const asked = new Asked();
    this.open.add(asked);
    try {
      return await ask(asked);
    } finally {
      this.open.delete(asked);
    }
  }
}
