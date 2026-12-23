// SPDX-License-Identifier: AGPL-3.0-or-later
// Dialogue colors (UI-05): the color of each character's spoken lines.
//
// `ui.dialogue_colors` turns them on. `dialogue.color.<character id>` holds
// a character's own color or `theme` for the theme's; without it the color
// comes from the avatar. Both are user settings, so they follow the user to
// every tab and device. A message row sets the result as `--dialogue`, which
// app.css uses for quoted speech.

import { SvelteMap } from 'svelte/reactivity';
import { app } from '../app.svelte';
import { avatarUrl, library } from '../library/library.svelte';
import { isHex, mainColor, readable } from './color';
import { page } from './look.svelte';

export const DIALOGUE_KEY = 'ui.dialogue_colors';
export const colorKey = (character: number) => `dialogue.color.${character}`;

/** The picture is scaled down to this square before its colors are counted. */
const SAMPLE = 48;

async function readAvatar(url: string): Promise<string | null> {
  const img = new Image();
  img.src = url;
  await img.decode();
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = SAMPLE;
  const ctx = canvas.getContext('2d', { willReadFrequently: true });
  if (!ctx) return null;
  ctx.drawImage(img, 0, 0, SAMPLE, SAMPLE);
  return mainColor(ctx.getImageData(0, 0, SAMPLE, SAMPLE).data);
}

export class DialogueColors {
  /** Main color by image hash; null for a picture without one. */
  private avatars = new SvelteMap<string, string | null>();
  private reading = new Set<string>();

  constructor(private read: (url: string) => Promise<string | null> = readAvatar) {}

  get on(): boolean {
    return app.userSettings[DIALOGUE_KEY]?.value === true;
  }

  /** What is set for a character: `avatar`, `theme` or a color. */
  choice(character: number): string {
    const v = app.userSettings[colorKey(character)]?.value;
    return v === 'theme' || isHex(v) ? v : 'avatar';
  }

  /** The character's color before it is made readable; null for the theme's. */
  raw(character: number): string | null {
    const c = this.choice(character);
    if (c === 'theme') return null;
    if (c !== 'avatar') return c;
    const hash = library.byId(character)?.image;
    return (hash && this.avatars.get(hash)) || null;
  }

  /** The color to show on the current theme; null for the theme's own. */
  shown(character: number): string | null {
    const c = this.on ? this.raw(character) : null;
    return c && readable(c, page.surfaces);
  }

  /** Reads the avatar's color if `shown` needs it. Call it in an effect. */
  need(character: number): void {
    if (!this.on || this.choice(character) !== 'avatar') return;
    void library.ensure().catch(() => undefined);
    const hash = library.byId(character)?.image;
    if (!hash || this.reading.has(hash)) return;
    // Kept after a success, so each picture is read once. A failed read
    // shows the theme's color and is tried again by the next row.
    this.reading.add(hash);
    this.read(avatarUrl(hash)!)
      .then((c) => this.avatars.set(hash, c))
      .catch(() => this.reading.delete(hash));
  }
}

export const dialogue = new DialogueColors();
