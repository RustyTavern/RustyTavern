// SPDX-License-Identifier: AGPL-3.0-or-later
// Saves of the Presets page, one after the other (#697). A field saves when
// it is left, so the next edit often comes before the last one is answered.
// Each edit is built from the preset as it is when its turn comes, so it
// keeps the edits before it and carries the revision they made.

import { ApiError } from '../api/http';
import { applyKey, type Preset } from './presets';

export interface Change {
  key: string;
  value: unknown;
}

export interface Edit {
  /** The preset as the page had it when the edit was made. */
  preset: Preset;
  /** The revisions the person saw when they made the edit. */
  seen: Record<string, number>;
  build: (p: Preset) => Change[];
  /** The one field this sets, so that a later edit of it replaces this one. */
  field?: string;
}

interface Io {
  /** The copy the page shows now, or `p` when it shows another preset. */
  current(p: Preset): Preset;
  send(id: number, changes: (Change & { base_rev: number })[]): Promise<{ rev: number; revs: number[] }>;
  /** Another tab saved one of the keys first. */
  refused(edit: Edit): Promise<void> | void;
  failed(e: unknown): void;
  saved(edit: Edit): void;
}

const copy = <T>(v: T): T => JSON.parse(JSON.stringify(v)) as T;

export class PresetSaves {
  private last: Promise<unknown> = Promise.resolve();
  /** The value on its way to the server, by preset and key. */
  private sending = new Map<string, string>();
  /** The newest revision saved from here, by preset and key. */
  private own = new Map<string, number>();

  constructor(private io: Io) {}

  /** Runs `task` when everything before it is done. */
  run<T>(task: () => Promise<T>): Promise<T> {
    const out = this.last.then(task);
    this.last = out.catch(() => undefined);
    return out;
  }

  /** Queues an edit. True once the server has it. */
  add(preset: Preset, build: Edit['build'], field?: string): Promise<boolean> {
    const edit: Edit = { preset, seen: { ...preset.revs }, build, field };
    return this.run(() => this.save(edit));
  }

  /** Whether a change the server reports is the save under way here. */
  isOwn(id: number, key: string, value: unknown, rev: number): boolean {
    const at = `${id} ${key}`;
    if (this.sending.get(at) !== JSON.stringify(value)) return false;
    // Noted here too, because the answer may get lost.
    this.own.set(at, rev);
    return true;
  }

  private async save(edit: Edit): Promise<boolean> {
    const id = edit.preset.id;
    const at = (key: string) => `${id} ${key}`;
    const now = this.io.current(edit.preset);
    const changes = copy(edit.build(now));
    if (!changes.length) return false;
    for (const c of changes) this.sending.set(at(c.key), JSON.stringify(c.value));
    try {
      const r = await this.io.send(
        id,
        changes.map((c) => {
          const rev = now.revs[c.key] ?? 0;
          // A revision from another tab that came in while this edit waited
          // was not seen by the person, so the server has to refuse it.
          return { ...c, base_rev: rev === this.own.get(at(c.key)) ? rev : (edit.seen[c.key] ?? 0) };
        }),
      );
      const shown = this.io.current(edit.preset);
      changes.forEach((c, i) => {
        const rev = r.revs[i] ?? 0;
        this.own.set(at(c.key), rev);
        if (rev >= (shown.revs[c.key] ?? 0)) applyKey(shown, c.key, copy(c.value), rev);
      });
      shown.rev = Math.max(shown.rev, r.rev);
      this.io.saved(edit);
      return true;
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') await this.io.refused(edit);
      else this.io.failed(e);
      return false;
    } finally {
      for (const c of changes) this.sending.delete(at(c.key));
    }
  }
}
