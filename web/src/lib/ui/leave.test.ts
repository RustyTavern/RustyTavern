// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { Guards, type Guard, type LeaveChoice } from './leave';

function guard(dirty: boolean, saves = true) {
  const g = {
    isDirty: dirty,
    saved: 0,
    discarded: 0,
    dirty: () => g.isDirty,
    save: async () => {
      g.saved++;
      if (saves) g.isDirty = false;
      return saves;
    },
    discard: () => {
      g.discarded++;
      g.isDirty = false;
    },
    what: () => 'Aria',
  };
  return g satisfies Guard;
}

const answer = (c: LeaveChoice) => {
  const calls: string[] = [];
  const ask = async (what: string) => {
    calls.push(what);
    return c;
  };
  return { ask, calls };
};

describe('leaving an editor', () => {
  it('closes without asking when nothing is unsaved', async () => {
    const gs = new Guards();
    gs.add('character:1', guard(false));
    const a = answer('stay');
    expect(await gs.mayLeave('character:1', a.ask)).toBe(true);
    expect(await gs.mayLeave('library', a.ask)).toBe(true);
    expect(a.calls).toEqual([]);
  });

  it('keeps the tab open when the user keeps editing', async () => {
    const gs = new Guards();
    const g = guard(true);
    gs.add('character:1', g);
    const a = answer('stay');
    expect(await gs.mayLeave('character:1', a.ask)).toBe(false);
    expect(a.calls).toEqual(['Aria']);
    expect(g.saved + g.discarded).toBe(0);
  });

  it('discards and closes', async () => {
    const gs = new Guards();
    const g = guard(true);
    gs.add('character:1', g);
    expect(await gs.mayLeave('character:1', answer('discard').ask)).toBe(true);
    expect(g.discarded).toBe(1);
    expect(gs.anyDirty()).toBe(false);
  });

  it('saves and closes, but stays open when the save fails', async () => {
    const gs = new Guards();
    const ok = guard(true);
    gs.add('a', ok);
    expect(await gs.mayLeave('a', answer('save').ask)).toBe(true);
    expect(ok.saved).toBe(1);
    const bad = guard(true, false);
    gs.add('b', bad);
    expect(await gs.mayLeave('b', answer('save').ask)).toBe(false);
    expect(gs.anyDirty()).toBe(true);
  });

  it('an old editor removing itself does not remove a newer one', async () => {
    const gs = new Guards();
    const off = gs.add('a', guard(true));
    gs.add('a', guard(true));
    off();
    expect(gs.pending('a')).toBeDefined();
  });

  it('asks for every page inside the tab with unsaved changes', async () => {
    const gs = new Guards();
    const [css, lore, other] = [guard(true), guard(true), guard(true)];
    gs.add('settings/appearance', css);
    gs.add('settings/world_info', lore);
    gs.add('settings_page:tabs', other);
    const a = answer('discard');
    expect(await gs.mayLeave('settings', a.ask)).toBe(true);
    expect(a.calls).toHaveLength(2);
    expect([css.discarded, lore.discarded, other.discarded]).toEqual([1, 1, 0]);
    expect(gs.pending('settings/appearance')).toBeUndefined();
  });

  it('stays when one of its pages cannot be saved', async () => {
    const gs = new Guards();
    gs.add('settings/appearance', guard(true, false));
    expect(await gs.mayLeave('settings', answer('save').ask)).toBe(false);
  });
});
