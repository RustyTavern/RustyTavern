// SPDX-License-Identifier: AGPL-3.0-or-later
// Puts the theme, the fonts and the user's CSS on the page. Each is a style
// sheet of its own: theme and fonts in the head, custom CSS at the end of
// the document, so it comes after every component's styles and wins.

import { isHex, toHex } from './color';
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

/** A theme variable's color on the page now, whatever way it was written. */
export function pageColor(name: string): string {
  const css = getComputedStyle(document.documentElement).getPropertyValue(`--${name}`).trim();
  if (isHex(css)) return css;
  // Custom CSS may use any notation, and a canvas reads them all.
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 1;
  const ctx = canvas.getContext('2d');
  if (!ctx) return '#000000';
  ctx.fillStyle = css;
  ctx.fillRect(0, 0, 1, 1);
  return toHex(ctx.getImageData(0, 0, 1, 1).data);
}

class PageColors {
  /** What message text sits on: the chat, and the box that edits a message. */
  surfaces = $state.raw<string[]>([]);
  private last = '';

  /** Call after any style sheet changed. */
  measure(): void {
    const now = [pageColor('bg'), pageColor('bg-2')];
    // Compared outside the state: this runs inside the effects that apply a look.
    if (now.join() === this.last) return;
    this.last = now.join();
    this.surfaces = now;
  }
}

export const page = new PageColors();

function showLook(look: Look): void {
  document.documentElement.dataset.theme = look.base;
  sheet('rt-theme', document.head, lookCss(look));
  const bg = getComputedStyle(document.documentElement).getPropertyValue('--bg').trim();
  if (bg) document.querySelector('meta[name="theme-color"]')?.setAttribute('content', bg);
  page.measure();
}

export function applyLook(look: Look): void {
  showLook(look);
  localStorage.setItem(CACHE_KEY, JSON.stringify(look));
}

export function applyCustomCss(css: string): void {
  sheet('rt-custom-css', document.body, css);
  page.measure();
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
