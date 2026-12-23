// SPDX-License-Identifier: AGPL-3.0-or-later

/**
 * One value an extension keeps on the server, with the revision its next
 * change is based on. Changes are sent one after the other, and a value that
 * is stored already is not sent again.
 */
export class Stored {
  rev = 0;
  private text = 'null';
  private last: Promise<unknown> = Promise.resolve();

  constructor(private readonly post: (value: unknown, rev: number) => Promise<{ rev: number }>) {}

  /** What the server has. An answer older than a change made since is dropped. */
  set(value: unknown, rev: number): void {
    if (rev < this.rev) return;
    this.rev = rev;
    this.text = JSON.stringify(value);
  }

  get value(): unknown {
    return JSON.parse(this.text);
  }

  save(value: unknown): Promise<void> {
    const text = JSON.stringify(value);
    const run = this.last.then(async () => {
      if (text === this.text) return;
      this.rev = (await this.post(value, this.rev)).rev;
      this.text = text;
    });
    this.last = run.catch(() => undefined);
    return run;
  }

  /** Once no change is on its way. */
  idle(): Promise<unknown> {
    return this.last;
  }
}
