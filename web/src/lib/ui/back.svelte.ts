// SPDX-License-Identifier: AGPL-3.0-or-later
// One stack of things that Esc and the back button close (UI-08): dialogs,
// menus and, on phones, the open tab view. The newest visible one closes
// first. A phone's back button never leaves the app while something is open;
// with nothing open it does what the browser would.

import { untrack } from 'svelte';
import type { Attachment } from 'svelte/attachments';

export interface Closable {
  close: () => void;
  /** Element whose visibility decides whether this entry counts. Entries in hidden tabs are skipped. */
  el?: Element;
  /** False for entries that only the back button closes, not Esc. */
  esc?: boolean;
  /** Closes after everything else, whenever it was added. */
  last?: boolean;
}

class BackStack {
  // Raw: entries are compared by identity when removed.
  entries = $state.raw<Closable[]>([]);

  // Untracked: an effect that pushes must not rerun (and re-push) on every change.
  push(c: Closable): () => void {
    untrack(() => (this.entries = c.last ? [c, ...this.entries] : [...this.entries, c]));
    return () => untrack(() => (this.entries = this.entries.filter((x) => x !== c)));
  }

  /** The entry the next Esc or back would close. */
  top(forEsc: boolean): Closable | undefined {
    for (let i = this.entries.length - 1; i >= 0; i--) {
      const c = this.entries[i]!;
      if (forEsc && c.esc === false) continue;
      if (c.el && (!c.el.isConnected || c.el.getClientRects().length === 0)) continue;
      return c;
    }
    return undefined;
  }

  /** Closes the top entry; false when there was nothing to close. */
  closeTop(forEsc: boolean): boolean {
    const c = this.top(forEsc);
    if (!c) return false;
    c.close();
    return true;
  }

  get any(): boolean {
    return this.top(false) !== undefined;
  }
}

export const back = new BackStack();

/** `{@attach closable(onclose)}` on a dialog or menu: Esc and back close it while it is shown. */
export function closable(close: () => void): Attachment<Element> {
  return (el) => back.push({ close: () => close(), el });
}

/** True when a key press is meant for a text field, so global shortcuts leave it alone. */
export function typing(e: KeyboardEvent): boolean {
  const t = e.target as HTMLElement | null;
  if (!t) return false;
  return t.isContentEditable || t.tagName === 'TEXTAREA' || (t.tagName === 'INPUT' && !['checkbox', 'radio', 'button', 'range'].includes((t as HTMLInputElement).type)) || t.tagName === 'SELECT';
}

/**
 * Keeps one extra history entry while something can be closed, so the back
 * button closes it instead of leaving the page. Returns a cleanup.
 */
export function guardHistory(deps: () => unknown = () => undefined): () => void {
  // A reload keeps the guard entry; reuse it rather than stacking another.
  let guarded = !!(history.state as { rtGuard?: boolean } | null)?.rtGuard;
  let skipPop = 0;
  const onPop = () => {
    if (skipPop > 0) {
      skipPop--;
      return;
    }
    guarded = false;
    back.closeTop(false);
    // The closed entry may have been the last; sync() runs from the effect.
  };
  window.addEventListener('popstate', onPop);
  const stop = $effect.root(() => {
    $effect(() => {
      // Switching tabs changes which entries are visible.
      deps();
      const want = back.any;
      if (want && !guarded) {
        history.pushState({ rtGuard: true }, '', location.href);
        guarded = true;
      } else if (!want && guarded) {
        // Closed from the page itself: drop the guard so the next back leaves.
        if ((history.state as { rtGuard?: boolean } | null)?.rtGuard) {
          skipPop++;
          history.back();
        }
        guarded = false;
      }
    });
  });
  return () => {
    window.removeEventListener('popstate', onPop);
    stop();
  };
}
