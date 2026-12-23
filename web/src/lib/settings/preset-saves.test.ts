// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { ApiError } from '../api/http';
import { PresetSaves, type Edit } from './preset-saves';
import { applyKey, promptEntry, type Preset } from './presets';

const preset = (): Preset => ({ id: 1, kind: 'generation', name: 'P', rev: 1, section: '', data: { prompts: [{ identifier: 'a' }] }, layout: {}, revs: {} });

/** A server that holds every answer until `answer()`. */
function setup() {
  const page = preset();
  const revs: Record<string, number> = {};
  const values: Record<string, unknown> = {};
  let rev = 1;
  const waiting: (() => void)[] = [];
  const refused: Edit[] = [];
  const failed: unknown[] = [];
  let down = false;
  const store = (key: string, value: unknown) => {
    values[key] = value;
    return (revs[key] = ++rev);
  };
  const saves = new PresetSaves({
    current: () => page,
    send: (_id, changes) =>
      new Promise((ok, no) =>
        waiting.push(() => {
          if (down) return no(new Error('offline'));
          if (changes.some((c) => c.base_rev !== (revs[c.key] ?? 0))) return no(new ApiError(409, { error: 'conflict', message: 'Changed elsewhere.', outcome: 'not_applied' } as never));
          const saved = changes.map((c) => store(c.key, c.value));
          ok({ rev, revs: saved });
        }),
      ),
    refused: (e) => void refused.push(e),
    failed: (e) => void failed.push(e),
    saved: () => undefined,
  });
  const tick = () => new Promise((ok) => setTimeout(ok));
  return {
    page, values, refused, failed, saves, waiting, store, tick,
    setDown: (v: boolean) => (down = v),
    async answer() {
      await tick();
      waiting.shift()!();
      await tick();
    },
  };
}

const set = (field: string, value: string): Edit['build'] => (p) => [{ key: 'prompts/a', value: { ...promptEntry(p.data, 'a'), [field]: value } }];

describe('preset saves', () => {
  it('sends one at a time and keeps edits made meanwhile to the same entry', async () => {
    const s = setup();
    const done = [s.saves.add(s.page, set('name', 'N')), s.saves.add(s.page, set('content', 'C'))];
    await s.tick();
    expect(s.waiting).toHaveLength(1);
    await s.answer();
    await s.answer();
    expect(await Promise.all(done)).toEqual([true, true]);
    expect(s.values['prompts/a']).toEqual({ identifier: 'a', name: 'N', content: 'C' });
    expect(s.refused).toEqual([]);
  });

  it('does not write over a change from another tab that came while an edit waited', async () => {
    const theirs = { identifier: 'a', name: 'theirs' };
    const s = setup();
    void s.saves.add(s.page, () => [{ key: 'x', value: 1 }]);
    const waited = s.saves.add(s.page, set('name', 'mine'));
    await s.tick();
    // The page has it before the edit goes out, but the person did not see it.
    applyKey(s.page, 'prompts/a', theirs, s.store('prompts/a', theirs));
    await s.answer();
    await s.answer();
    expect(await waited).toBe(false);
    expect(s.values['prompts/a']).toEqual(theirs);
    expect(s.refused).toHaveLength(1);
  });

  it('goes on after a save that failed', async () => {
    const s = setup();
    const first = s.saves.add(s.page, set('name', 'N'));
    const second = s.saves.add(s.page, set('content', 'C'));
    s.setDown(true);
    await s.answer();
    s.setDown(false);
    await s.answer();
    expect(await first).toBe(false);
    expect(await second).toBe(true);
    expect(s.failed).toHaveLength(1);
  });

  it('knows its own change when the event comes and the answer is lost', async () => {
    const s = setup();
    void s.saves.add(s.page, set('name', 'N'));
    const second = s.saves.add(s.page, set('content', 'C'));
    await s.tick();
    const value = { identifier: 'a', name: 'N' };
    const rev = s.store('prompts/a', value);
    expect(s.saves.isOwn(1, 'prompts/a', value, rev)).toBe(true);
    applyKey(s.page, 'prompts/a', value, rev);
    s.setDown(true);
    await s.answer();
    s.setDown(false);
    await s.answer();
    expect(await second).toBe(true);
    expect(s.values['prompts/a']).toEqual({ identifier: 'a', name: 'N', content: 'C' });
  });
});
