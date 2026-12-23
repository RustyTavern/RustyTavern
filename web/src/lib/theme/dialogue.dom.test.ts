// @vitest-environment jsdom
// SPDX-License-Identifier: AGPL-3.0-or-later
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { CharacterEntry } from '../api/types';
import { app } from '../app.svelte';
import { library } from '../library/library.svelte';
import { AA, contrast } from './color';
import { DIALOGUE_KEY, DialogueColors, colorKey } from './dialogue.svelte';
import { page } from './look.svelte';

const DARK = ['#15171d', '#101217'];
const LIGHT = ['#f7f8fa', '#eceef3'];
const set = (o: Record<string, unknown>) => (app.userSettings = Object.fromEntries(Object.entries(o).map(([k, value]) => [k, { value, rev: 1 }])));
const settled = () => new Promise((r) => setTimeout(r));

beforeEach(() => {
  library.characters = [{ id: 1, image: 'aa' }, { id: 2, image: 'bb' }, { id: 3, image: null }] as CharacterEntry[];
  library.loaded = true;
  page.surfaces = DARK;
  set({ [DIALOGUE_KEY]: true });
});

describe('dialogue colors', () => {
  it('are off by default, and then read no picture', async () => {
    const read = vi.fn(async () => '#e0a0a0');
    const d = new DialogueColors(read);
    set({ [colorKey(1)]: '#e0a0a0' });
    d.need(1);
    d.need(2);
    await settled();
    expect([d.shown(1), d.shown(2)]).toEqual([null, null]);
    expect(read).not.toHaveBeenCalled();
  });

  it('give each character the color of their picture, read once', async () => {
    const read = vi.fn(async (url: string) => (url.includes('aa') ? '#e0a0a0' : '#a0a0e0'));
    const d = new DialogueColors(read);
    for (const id of [1, 2, 3, 1, 2]) d.need(id);
    expect(d.shown(1)).toBeNull();
    await settled();
    expect([1, 2, 3].map((id) => d.shown(id))).toEqual(['#e0a0a0', '#a0a0e0', null]);
    expect(read).toHaveBeenCalledTimes(2);
  });

  it('take the color set on the character, or keep the theme, over the picture', async () => {
    const read = vi.fn(async () => '#e0a0a0');
    const d = new DialogueColors(read);
    set({ [DIALOGUE_KEY]: true, [colorKey(1)]: '#80ff80', [colorKey(2)]: 'theme' });
    d.need(1);
    d.need(2);
    await settled();
    expect([d.shown(1), d.shown(2)]).toEqual(['#80ff80', null]);
    expect(read).not.toHaveBeenCalled();
  });

  it('ignore a stored value that is not a color', () => {
    set({ [DIALOGUE_KEY]: true, [colorKey(3)]: 'red; background: url(x)' });
    expect(new DialogueColors().shown(3)).toBeNull();
  });

  it('stay readable when the theme changes, and keep the saved color', () => {
    const d = new DialogueColors();
    set({ [DIALOGUE_KEY]: true, [colorKey(1)]: '#80ff80' });
    page.surfaces = LIGHT;
    const c = d.shown(1)!;
    expect(c).not.toBe('#80ff80');
    for (const s of LIGHT) expect(contrast(c, s)).toBeGreaterThanOrEqual(AA);
    expect(d.choice(1)).toBe('#80ff80');
    page.surfaces = DARK;
    expect(d.shown(1)).toBe('#80ff80');
  });

  it('try a picture again after it failed to load', async () => {
    const read = vi.fn<(url: string) => Promise<string | null>>().mockRejectedValueOnce(new Error('gone')).mockResolvedValue('#e0a0a0');
    const d = new DialogueColors(read);
    d.need(1);
    await settled();
    expect(d.shown(1)).toBeNull();
    d.need(1);
    await settled();
    expect(d.shown(1)).toBe('#e0a0a0');
  });
});
