// SPDX-License-Identifier: AGPL-3.0-or-later
// Saves of one setting from one control, one after the other. A click on
// Reset first saves what was typed, and then starts from that save. When that
// one failed, it starts from what the person saw, so a change made elsewhere
// is still a conflict.

/** The new revision, `conflict` when a change made elsewhere is shown instead, or null when it was not saved. */
export type Saved = number | 'conflict' | null;

export class SaveTurn {
  private last: Promise<Saved> = Promise.resolve(null);
  private waiting = 0;

  /**
   * `revision` is the one the control shows now. `send` saves from the
   * revision `base`. It gives the revision the server answered with: the one
   * shown can already be a later change made elsewhere.
   */
  constructor(
    private readonly revision: () => number,
    private readonly send: (value: unknown, base: number) => Promise<Saved>,
  ) {}

  async save(value: unknown): Promise<Saved> {
    const seen = this.revision();
    const before = this.waiting ? this.last : null;
    this.waiting++;
    this.last = (async () => {
      const mine = await before;
      return this.send(value, typeof mine === 'number' ? mine : seen);
    })();
    try {
      return await this.last;
    } finally {
      this.waiting--;
    }
  }
}
