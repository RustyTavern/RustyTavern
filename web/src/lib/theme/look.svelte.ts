// SPDX-License-Identifier: AGPL-3.0-or-later
// Puts the theme, the fonts and the user's CSS on the page. Each is a style
// sheet of its own: theme and fonts in the head, custom CSS at the end of
// the document, so it comes after every component's styles and wins.

import { asLook, lookCss, type Look } from './themes';
import { FAMILY_KEY, SIZE_KEY, clampSize, fontsCss, readFonts, type Fonts, type Part } from './fonts';

/** The last theme shown here, so a reload does not flash the dark one. */
const CACHE_KEY = 'rt.look';

/** `?css=off` opens the page without custom CSS, for CSS that hides Settings. */
const cssOffByAddress = new URLSearchParams(globalThis.location?.search ?? '').get('css') === 'off';

function sheet(id: string, parent: HTMLElement, css: string): void {
  let el = document.getElementById(id);
  if (!css) {
    el?.remove();
    return;
  }
  if (!el) {
    el = document.createElement('style');
    el.id = id;
  }
  if (el.textContent !== css) el.textContent = css;
  if (el.parentElement !== parent || el.nextElementSibling) parent.append(el);
}

function showLook(look: Look): void {
  document.documentElement.dataset.theme = look.base;
  sheet('rt-theme', document.head, lookCss(look));
  const bg = getComputedStyle(document.documentElement).getPropertyValue('--bg').trim();
  if (bg) document.querySelector('meta[name="theme-color"]')?.setAttribute('content', bg);
}

export function applyLook(look: Look): void {
  showLook(look);
  localStorage.setItem(CACHE_KEY, JSON.stringify(look));
}

export function applyCustomCss(css: string): void {
  sheet('rt-custom-css', document.body, css);
}

class FontSettings {
  fonts = $state<Fonts>(readFonts((k) => localStorage.getItem(k)));

  apply(): void {
    sheet('rt-fonts', document.head, fontsCss(this.fonts));
  }

  private save(key: string, value: string): void {
    if (value) localStorage.setItem(key, value);
    else localStorage.removeItem(key);
    this.apply();
  }

  setFamily(part: Part, family: string): void {
    this.fonts[part].family = family;
    this.save(FAMILY_KEY[part], family.trim());
  }

  setSize(part: Part, size: number | null): void {
    this.fonts[part].size = size === null ? null : clampSize(part, size);
    this.save(SIZE_KEY[part], size === null ? '' : String(this.fonts[part].size));
  }

  /** Another tab on this device changed a font. */
  reload(): void {
    this.fonts = readFonts((k) => localStorage.getItem(k));
    this.apply();
  }
}

export const fontSettings = new FontSettings();
export const customCssOff = cssOffByAddress;

/** Before the app mounts: what this device showed last. */
export function restoreLook(): void {
  try {
    const look = asLook(JSON.parse(localStorage.getItem(CACHE_KEY) ?? 'null'));
    if (look) showLook(look);
  } catch {
    // A broken copy only means the default colors until settings load.
  }
  fontSettings.apply();
  const keys: string[] = [...Object.values(FAMILY_KEY), ...Object.values(SIZE_KEY)];
  addEventListener('storage', (e) => {
    if (e.key === null || keys.includes(e.key)) fontSettings.reload();
  });
}
