// SPDX-License-Identifier: AGPL-3.0-or-later
// Saves of one setting from one control, one after the other. A click on
// Reset first saves what was typed, and then starts from that save. When that
// one failed, it starts from what the person saw, so a change made elsewhere
// is still a conflict.

export class SaveTurn {
  private last: Promise<number | null> = Promise.resolve(null);
  private waiting = 0;

  /**
   * `revision` is the one the control shows now. `send` saves from the
   * revision `base` and says whether it was saved.
   */
  constructor(
    private readonly revision: () => number,
    private readonly send: (value: unknown, base: number) => Promise<boolean>,
  ) {}

  async save(value: unknown): Promise<void> {
    const seen = this.revision();
    const before = this.waiting ? this.last : null;
    this.waiting++;
    this.last = (async () => {
      const mine = await before;
      return (await this.send(value, mine ?? seen)) ? this.revision() : null;
    })();
    try {
      await this.last;
    } finally {
      this.waiting--;
    }
  }
}
