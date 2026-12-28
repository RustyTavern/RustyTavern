// SPDX-License-Identifier: AGPL-3.0-or-later
// Saves of one scope's settings, those of one key one after the other (#921).
// A second change made before the first is answered would otherwise carry the
// same revision, and the server would refuse it as a change made elsewhere.

import type { Entry } from '../api/types';

type Entries = Record<string, Entry>;

interface Turn {
  /** The save before the next one. None yet: the first goes out at once. */
  last?: Promise<unknown>;
  /** The values not answered yet: the one on its way, then those that wait. */
  values: unknown[];
  /** The newest revision saved here, or the one the first save started from. */
  rev: number;
  /** The revisions this page started from or made while the turn runs. */
  own: Set<number>;
}

export class KeyTurns {
  private readonly turns = new Map<string, Turn>();

  /**
   * Runs `send` when the earlier saves of `key` are answered; it gives the new
   * revision. `seen` is the revision the person saw. When that is one of ours,
   * `send` gets the newest of ours. Any other came from elsewhere and is kept,
   * so a change made elsewhere that nobody here saw is still a conflict.
   */
  async save(key: string, value: unknown, seen: number, send: (base: number) => Promise<number>): Promise<void> {
    const turn = this.turns.get(key) ?? { values: [], rev: seen, own: new Set([seen]) };
    this.turns.set(key, turn);
    turn.values.push(value);
    const before = turn.last;
    const run = (async () => {
      if (before) await before;
      try {
        turn.rev = await send(turn.own.has(seen) ? turn.rev : seen);
        turn.own.add(turn.rev);
      } finally {
        turn.values.shift();
        if (!turn.values.length) this.turns.delete(key);
      }
    })();
    // One that failed does not stop the next.
    turn.last = run.catch(() => undefined);
    return run;
  }

  /**
   * To be called when a save from here was put in `entries`. While later ones
   * wait, the newest value picked is shown: with an older one a number box
   * would jump back, and the next press would count from there.
   */
  saved(entries: Entries, key: string, rev: number): void {
    if (!(key in entries) || entries[key]!.rev === rev) this.showNewest(entries, key, rev);
  }

  /** The same for a change heard as an event, which may be the save on its way. */
  heard(entries: Entries, key: string, value: unknown, rev: number): void {
    const turn = this.turns.get(key);
    if (turn && JSON.stringify(turn.values[0]) === JSON.stringify(value)) this.showNewest(entries, key, rev);
  }

  private showNewest(entries: Entries, key: string, rev: number): void {
    const values = this.turns.get(key)?.values ?? [];
    if (values.length < 2) return;
    const value = values.at(-1);
    if (value === null) delete entries[key];
    else entries[key] = { value, rev } as Entry;
  }
}
