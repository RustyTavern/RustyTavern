// SPDX-License-Identifier: AGPL-3.0-or-later
// Replies you have not seen yet (GEN-08): a reply that finishes in a chat you
// are not looking at marks it unread until you open it. Kept per device in
// localStorage, so every page of this browser shows the same marks.

const KEY = 'rt.unread';
const NOTIFY_KEY = 'rt.notify';

function read(): Set<number> {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? '[]') as unknown;
    return new Set(Array.isArray(v) ? v.filter((x): x is number => typeof x === 'number') : []);
  } catch {
    return new Set();
  }
}

class Unread {
  ids = $state.raw<Set<number>>(read());
  /** This page is on screen (not a hidden browser tab or minimized window). */
  pageVisible = $state(typeof document === 'undefined' || document.visibilityState === 'visible');
  /** Desktop notifications while this page is in the background, chosen per device. */
  notify = $state(typeof localStorage !== 'undefined' && localStorage.getItem(NOTIFY_KEY) === '1');

  constructor() {
    if (typeof window === 'undefined') return;
    window.addEventListener('storage', (e) => {
      if (e.key === KEY) this.ids = read();
      if (e.key === NOTIFY_KEY) this.notify = e.newValue === '1';
    });
    document.addEventListener('visibilitychange', () => (this.pageVisible = document.visibilityState === 'visible'));
  }

  get count(): number {
    return this.ids.size;
  }

  has(id: number): boolean {
    return this.ids.has(id);
  }

  mark(id: number): void {
    if (this.ids.has(id)) return;
    this.ids = new Set([...this.ids, id]);
    this.save();
  }

  clear(id: number): void {
    if (!this.ids.has(id)) return;
    const next = new Set(this.ids);
    next.delete(id);
    this.ids = next;
    this.save();
  }

  /** Drops marks for chats that no longer exist. */
  retain(keep: (id: number) => boolean): void {
    const next = new Set([...this.ids].filter(keep));
    if (next.size === this.ids.size) return;
    this.ids = next;
    this.save();
  }

  private save(): void {
    localStorage.setItem(KEY, JSON.stringify([...this.ids]));
  }

  /** Turns desktop notifications on or off; on asks the browser first. Returns what it ended up as. */
  async setNotify(on: boolean): Promise<boolean> {
    if (on) {
      if (typeof Notification === 'undefined') return false;
      const p = Notification.permission === 'default' ? await Notification.requestPermission() : Notification.permission;
      if (p !== 'granted') return false;
    }
    this.notify = on;
    localStorage.setItem(NOTIFY_KEY, on ? '1' : '0');
    return on;
  }

  get notifySupported(): boolean {
    return typeof Notification !== 'undefined';
  }

  get notifyBlocked(): boolean {
    return typeof Notification !== 'undefined' && Notification.permission === 'denied';
  }
}

export const unread = new Unread();
