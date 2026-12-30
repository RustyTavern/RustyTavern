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
  /** The revision of the save on its way, when its event came before its answer. */
  early?: number;
}

/** A save made here and answered, whose event has not come yet. */
interface Unheard {
  value: unknown;
  rev: number;
}

export class KeyTurns {
  private readonly turns = new Map<string, Turn>();
  /** Per key, oldest first. Kept when the turn ends: events can come later still. */
  private readonly unheard = new Map<string, Unheard[]>();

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
    const turn = this.turns.get(key);
    if (!turn) return;
    if (turn.early !== rev) this.unheard.set(key, [...(this.unheard.get(key) ?? []), { value: turn.values[0], rev }]);
    delete turn.early;
    if (turn.values.length > 1 && (!(key in entries) || entries[key]!.rev === rev)) show(entries, key, turn.values.at(-1), rev);
  }

  /**
   * To be called when a change heard as an event was put in `entries`. It may
   * be a save from here, heard before or after its answer. One heard after it
   * is older than what was saved or picked since, so that is shown again.
   */
  heard(entries: Entries, key: string, value: unknown, rev: number): void {
    const turn = this.turns.get(key);
    const list = this.unheard.get(key) ?? [];
    const at = list.findIndex((s) => s.rev === rev && same(s.value, value));
    if (at >= 0) {
      // Events come in order: those for earlier saves will not come any more.
      const later = list.slice(at + 1);
      if (later.length) this.unheard.set(key, later);
      else this.unheard.delete(key);
      if (turn) show(entries, key, turn.values.at(-1), turn.rev);
      else if (later.length) show(entries, key, later.at(-1)!.value, later.at(-1)!.rev);
    } else if (turn && same(turn.values[0], value)) {
      turn.early = rev;
      if (turn.values.length > 1) show(entries, key, turn.values.at(-1), rev);
    }
  }
}

function show(entries: Entries, key: string, value: unknown, rev: number): void {
  if (value === null) delete entries[key];
  else entries[key] = { value, rev } as Entry;
}

/** Equal as JSON. The server gives an object's keys back in its own order. */
function same(a: unknown, b: unknown): boolean {
  const sorted = (v: unknown) =>
    JSON.stringify(v, (_, x: unknown) => (x && typeof x === 'object' && !Array.isArray(x) ? Object.fromEntries(Object.entries(x).sort()) : x));
  return sorted(a) === sorted(b);
}
