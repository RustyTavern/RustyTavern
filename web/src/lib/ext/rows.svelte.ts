// SPDX-License-Identifier: AGPL-3.0-or-later
// Which messages are in view for which message renderer (EXT-12). The chat
// list is virtualized, so rows come and go all the time; this turns that
// into the lifecycle in sdk/ui/index.d.ts: mount, updates, unmount. It keeps
// a scroll cheap for the extension and still for the reader.

import type { Message } from '../api/types';
import type { Node } from './validate';

export const ROWS = {
  /** Changes are gathered this long, in ms, and a row must stay this long to be mounted. */
  settleMs: 100,
  /**
   * And this many drawn frames. A slow device draws few of them during a fast
   * scroll, so by time alone every row that only passes would count as settled.
   */
  settleFrames: 6,
  /** The same while a reply is written, which changes its row all the time. */
  writingMs: 300,
  /** Views kept for rows that left, so they come back at their full height. */
  kept: 500,
};

export interface View {
  /** Which render this is; goes back with every press. */
  view: number;
  nodes: Node[];
}

/** Slot numbers to unmount, and the slots to update and mount. */
export interface Batch {
  unmount: number[];
  update: Slot[];
  mount: Slot[];
}

const isWriting = (m: Message) => m.status === 'streaming' || m.status === 'queued';

/** One message in view, for one renderer. */
export class Slot {
  /** What to show: the extension's view, or the one kept from last time. */
  view = $state.raw<View | null>(null);
  /** False while `view` is a kept one: the extension does not know its buttons. */
  live = $state(false);
  mounted = false;
  readonly openedAt = Date.now();
  /** Drawn since it opened, until it is mounted. */
  frames = 0;
  closed = false;

  constructor(
    readonly id: number,
    readonly extension: string,
    readonly renderer: string,
    public message: Message,
  ) {}

  get key(): string {
    return `${this.extension} ${this.renderer} ${this.message.id}`;
  }
}

class Rows {
  /** Hands a batch to the extension. Set by the host. */
  send: (extension: string, batch: Batch) => void = () => undefined;
  private slots = new Map<number, Slot>();
  private lastId = 0;
  /** Oldest first. */
  private kept = new Map<string, View>();
  private changed = new Set<Slot>();
  /** Opened and not settled yet. */
  private waiting = new Set<Slot>();
  private watching = false;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private due = Infinity;

  open(extension: string, renderer: string, message: Message): Slot {
    const slot = new Slot(++this.lastId, extension, renderer, message);
    slot.view = this.kept.get(slot.key) ?? null;
    this.slots.set(slot.id, slot);
    this.waiting.add(slot);
    if (!this.watching) {
      this.watching = true;
      requestAnimationFrame(() => this.frame());
    }
    return slot;
  }

  update(slot: Slot, message: Message): void {
    slot.message = message;
    // One that is not mounted yet gets the newest message with its mount.
    if (slot.mounted && !slot.closed) this.queue(slot, isWriting(message) ? ROWS.writingMs : ROWS.settleMs);
  }

  close(slot: Slot): void {
    slot.closed = true;
    this.slots.delete(slot.id);
    if (slot.mounted) this.queue(slot, ROWS.settleMs);
    else this.waiting.delete(slot);
  }

  /** The extension drew a message. One that left view meanwhile is no error. */
  draw(extension: string, id: number, view: View): void {
    const slot = this.slots.get(id);
    if (slot?.extension !== extension) return;
    slot.view = view;
    slot.live = true;
    this.kept.delete(slot.key);
    if (view.nodes.length === 0) return;
    this.kept.set(slot.key, view);
    if (this.kept.size > ROWS.kept) this.kept.delete(this.kept.keys().next().value!);
  }

  /** Forgets an extension that stopped. */
  clear(extension: string): void {
    for (const set of [this.changed, this.waiting]) for (const s of set) if (s.extension === extension) set.delete(s);
    for (const [id, s] of this.slots) if (s.extension === extension) this.slots.delete(id);
    for (const key of this.kept.keys()) if (key.startsWith(`${extension} `)) this.kept.delete(key);
  }

  private queue(slot: Slot, wait: number): void {
    this.changed.add(slot);
    const at = Date.now() + wait;
    if (at >= this.due) return;
    clearTimeout(this.timer);
    this.due = at;
    this.timer = setTimeout(() => this.flush(), wait);
  }

  /** Mounts the rows that have settled. Runs only while some have not. */
  private frame(): void {
    const now = Date.now();
    let settled = false;
    for (const s of this.waiting) {
      if (++s.frames < ROWS.settleFrames || now - s.openedAt < ROWS.settleMs) continue;
      this.waiting.delete(s);
      this.changed.add(s);
      settled = true;
    }
    if (settled) this.flush();
    this.watching = this.waiting.size > 0;
    if (this.watching) requestAnimationFrame(() => this.frame());
  }

  private flush(): void {
    clearTimeout(this.timer);
    this.due = Infinity;
    const batches = new Map<string, Batch>();
    for (const s of this.changed) {
      let b = batches.get(s.extension);
      if (!b) batches.set(s.extension, (b = { unmount: [], update: [], mount: [] }));
      if (s.closed) b.unmount.push(s.id);
      else if (s.mounted) b.update.push(s);
      else {
        s.mounted = true;
        b.mount.push(s);
      }
    }
    this.changed.clear();
    for (const [extension, batch] of batches) this.send(extension, batch);
  }
}

export const rows = new Rows();
