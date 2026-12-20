// SPDX-License-Identifier: AGPL-3.0-or-later
// Phone keyboard and viewport handling (UI-12).
//
// - The keyboard height is applied once, after the viewport has settled,
//   as the CSS variable --kb. Setting it on every animation frame makes iOS
//   restyle the whole page each frame (TauriTavern found this the hard way).
// - The app height (--app-h) changes only when the width changes (rotation,
//   window resize), never when the keyboard opens, so the chat does not
//   re-lay out under the user's thumb.

const SETTLE_MS = 120;

export function watchViewport(root: HTMLElement = document.documentElement): () => void {
  const vv = window.visualViewport;
  let width = window.innerWidth;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let kb = -1;

  const setHeight = () => root.style.setProperty('--app-h', `${window.innerHeight}px`);
  setHeight();

  const apply = () => {
    const h = vv ? Math.max(0, Math.round(window.innerHeight - vv.height - vv.offsetTop)) : 0;
    // Small differences are browser chrome sliding, not a keyboard.
    const next = h < 80 ? 0 : h;
    if (next !== kb) {
      kb = next;
      root.style.setProperty('--kb', `${kb}px`);
      root.classList.toggle('kb-open', kb > 0);
    }
  };

  const onResize = () => {
    if (window.innerWidth !== width) {
      width = window.innerWidth;
      setHeight();
    }
    clearTimeout(timer);
    timer = setTimeout(apply, SETTLE_MS);
  };

  apply();
  vv?.addEventListener('resize', onResize);
  window.addEventListener('resize', onResize);
  return () => {
    vv?.removeEventListener('resize', onResize);
    window.removeEventListener('resize', onResize);
    clearTimeout(timer);
  };
}

export function isPhoneWidth(): boolean {
  return window.matchMedia('(max-width: 720px)').matches;
}
