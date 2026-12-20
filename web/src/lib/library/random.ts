// SPDX-License-Identifier: AGPL-3.0-or-later
// Random character picker (LIB-15) over whatever the library filter shows.
// Picks come from a shuffled pool, so every character comes up once before
// any repeats; changing the filter or the mode starts a new pool.

export type RandomMode = 'any' | 'unchatted';

export interface Pickable {
  id: number;
  last_chat_at: number | null;
}

export function eligible<T extends Pickable>(list: readonly T[], mode: RandomMode): T[] {
  return mode === 'unchatted' ? list.filter((c) => c.last_chat_at === null) : [...list];
}

/** Fisher-Yates, in place. */
export function shuffle<T>(xs: T[], rng: () => number = Math.random): T[] {
  for (let i = xs.length - 1; i > 0; i--) {
    const j = Math.floor(rng() * (i + 1));
    const t = xs[i]!;
    xs[i] = xs[j]!;
    xs[j] = t;
  }
  return xs;
}

export class RandomPool {
  private key: string | null = null;
  private pool: number[] = [];
  private last: number | null = null;

  /** Picks the next character, or `null` when none fits. `key` names the filter. */
  pick<T extends Pickable>(list: readonly T[], mode: RandomMode, key: string, rng: () => number = Math.random): T | null {
    const fits = eligible(list, mode);
    if (!fits.length) return null;
    const byId = new Map(fits.map((c) => [c.id, c]));
    const k = `${mode}|${key}`;
    if (k !== this.key) {
      this.key = k;
      this.pool = [];
      this.last = null;
    }
    // A character chatted with, deleted or filtered out since stays out.
    this.pool = this.pool.filter((id) => byId.has(id));
    if (!this.pool.length) {
      this.pool = shuffle([...byId.keys()], rng);
      // A new round must not start with the one just shown.
      const end = this.pool.length - 1;
      if (end > 0 && this.pool[end] === this.last) {
        this.pool[end] = this.pool[0]!;
        this.pool[0] = this.last;
      }
    }
    const id = this.pool.pop()!;
    this.last = id;
    return byId.get(id)!;
  }

  /** How many more can be picked before one repeats. */
  get left(): number {
    return this.pool.length;
  }
}
