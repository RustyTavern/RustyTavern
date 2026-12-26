// SPDX-License-Identifier: AGPL-3.0-or-later
// Unsaved changes in an editor (CHAT-21). Switching tabs keeps a draft, so
// only closing a tab (or the page) asks. Each editor registers a guard for
// its tab; closing that tab asks to save, discard or keep editing. Pure, so
// it is unit tested; the question itself is asked by the caller.

export type LeaveChoice = 'save' | 'discard' | 'stay';

export interface Guard {
  /** Whether there is anything to lose. */
  dirty(): boolean;
  /** Saves; resolves to whether everything is saved now. */
  save(): Promise<boolean>;
  /** Throws the unsaved changes away. */
  discard(): void;
  /** What the question names, such as "Seraphina". */
  what(): string;
}

export class Guards {
  private byKey = new Map<string, Guard>();

  /** Registers the guard for a tab, or as `tab/page` for a page inside one; returns the function that removes it. */
  add(key: string, g: Guard): () => void {
    this.byKey.set(key, g);
    return () => {
      if (this.byKey.get(key) === g) this.byKey.delete(key);
    };
  }

  /** The guard of a tab, or of a page inside it, with unsaved changes. */
  pending(key: string): Guard | undefined {
    for (const [k, g] of this.byKey) if ((k === key || k.startsWith(`${key}/`)) && g.dirty()) return g;
    return undefined;
  }

  /** Whether any tab has unsaved changes (closing the page warns). */
  anyDirty(): boolean {
    for (const g of this.byKey.values()) if (g.dirty()) return true;
    return false;
  }

  /**
   * Whether the tab may close. `ask` puts the question to the user; it is
   * only called when there is something to lose.
   */
  async mayLeave(key: string, ask: (what: string) => Promise<LeaveChoice>): Promise<boolean> {
    for (let g = this.pending(key); g; g = this.pending(key)) {
      const choice = await ask(g.what());
      if (choice === 'stay') return false;
      if (choice === 'discard') g.discard();
      else if (!(await g.save())) return false;
    }
    return true;
  }
}
