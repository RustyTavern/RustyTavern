// SPDX-License-Identifier: AGPL-3.0-or-later
// Saves whose values are worked out from what is stored, such as taking one
// sampler out of an older object that holds several. Those that change the
// same key go one after the other (#927): made from the same revision, the
// second would be refused, and its value would put back what the first took out.

import type { Entry } from '../api/types';

type Entries = Record<string, Entry>;
type Values = Record<string, unknown>;

/** The saves of one key that are not answered yet. */
interface Turn {
  last: Promise<unknown>;
  open: number;
  /** The revisions this page started from or made while the turn runs. */
  own: Set<number>;
  /** What the newest save from here left. */
  newest: Entry | undefined;
}

const revOf = (e: Entry | undefined) => e?.rev ?? 0;

export class Reworks {
  private readonly turns = new Map<string, Turn>();

  /**
   * Runs `send` when the earlier saves of the same keys are answered, with the
   * values `change` makes from what those left and the entries it made them
   * from. `seen` is what the person saw. A key changed elsewhere since is not
   * taken from there, so that is still a conflict.
   */
  async save<T>(scope: string, seen: Entries, change: (entries: Entries) => Values, send: (values: Values, from: Entries) => Promise<number[] | T>): Promise<number[] | T> {
    const from = { ...seen };
    const mine = new Map(Object.keys(change(from)).map((key) => [key, this.join(scope, key, from[key])]));
    const before = [...mine.values()].map((turn) => turn.last);
    const run = (async () => {
      await Promise.all(before);
      for (const [key, turn] of mine) {
        if (!turn.own.has(revOf(from[key]))) continue;
        if (turn.newest) from[key] = turn.newest;
        else delete from[key];
      }
      const values = change(from);
      const revs = await send(values, from);
      if (Array.isArray(revs)) {
        Object.keys(values).forEach((key, i) => {
          const turn = mine.get(key);
          if (!turn) return;
          const rev = revs[i] ?? 0;
          turn.newest = values[key] === null ? undefined : ({ value: values[key], rev } as Entry);
          turn.own.add(rev);
        });
      }
      return revs;
    })();
    // One that failed does not stop the next.
    const settled = run.catch(() => undefined);
    for (const turn of mine.values()) turn.last = settled;
    try {
      return await run;
    } finally {
      for (const [key, turn] of mine) if (!--turn.open) this.turns.delete(id(scope, key));
    }
  }

  private join(scope: string, key: string, entry: Entry | undefined): Turn {
    const turn = this.turns.get(id(scope, key)) ?? { last: Promise.resolve(), open: 0, own: new Set([revOf(entry)]), newest: entry };
    turn.open++;
    this.turns.set(id(scope, key), turn);
    return turn;
  }
}

const id = (scope: string, key: string) => `${scope} ${key}`;
