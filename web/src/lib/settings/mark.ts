// SPDX-License-Identifier: AGPL-3.0-or-later
// Brings a setting found by the find box into view and marks it. Pages load
// their contents after they open, so the setting can appear late and what
// loads above it can push it away again.

const GIVE_UP_MS = 10_000;
const SETTLE_MS = 2_000;
const HANDS_ON = ['wheel', 'touchstart', 'pointerdown', 'keydown'] as const;

/** Marks the element with `data-marked`; the returned function takes that back. */
export function bringIntoView(root: HTMLElement, setting: string): () => void {
  let el: HTMLElement | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;

  function show(target: HTMLElement) {
    const r = target.getBoundingClientRect();
    const box = root.getBoundingClientRect();
    if (r.top >= box.top && r.bottom <= box.bottom) return;
    target.scrollIntoView?.({ block: r.height > box.height ? 'start' : 'center' });
  }

  function look() {
    const now = root.querySelector<HTMLElement>(`[data-setting~="${setting}"]`);
    if (!now) return;
    if (now !== el) {
      el?.removeAttribute('data-marked');
      el = now;
      for (let d = now.closest('details'); d; d = d.parentElement?.closest('details') ?? null) d.open = true;
      now.setAttribute('data-marked', '');
      if (!now.matches('button, input, textarea, a')) now.tabIndex = -1;
      now.focus({ preventScroll: true });
      clearTimeout(timer);
      timer = setTimeout(stop, SETTLE_MS);
    }
    show(now);
  }

  const observer = new MutationObserver(look);
  // Whoever starts to scroll or type decides where the page is from then on.
  function stop() {
    observer.disconnect();
    clearTimeout(timer);
    clearTimeout(listen);
    for (const e of HANDS_ON) document.removeEventListener(e, stop);
  }

  observer.observe(root, { childList: true, subtree: true });
  // After the key press that chose the setting is over: it is not a new one.
  const listen = setTimeout(() => {
    for (const e of HANDS_ON) document.addEventListener(e, stop, { passive: true });
  });
  timer = setTimeout(stop, GIVE_UP_MS);
  look();
  return () => {
    stop();
    el?.removeAttribute('data-marked');
  };
}
