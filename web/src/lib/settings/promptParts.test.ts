// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { builtIn, changesPromptOrder, moveBefore, PARTS, readOrder, step, switchPart, type Part, type PartRow } from './promptParts';

const names = (rows: PartRow[] | null) => rows?.map((r) => r.part);

describe('a stored order', () => {
  it('is every part once, also when some are missing, unknown or repeated', () => {
    expect(readOrder([])).toEqual(builtIn());
    const rows = readOrder([{ part: 'summary', on: false }, { part: 'moon', on: true }, null, 'history', { part: 'summary', on: true }, { on: true }]);
    expect(rows).toHaveLength(PARTS.length);
    expect(rows?.filter((r) => !r.on)).toEqual([{ part: 'summary', on: false }]);
  });

  it('puts a missing part after the one it follows', () => {
    const list = [...PARTS].reverse().filter((p) => p !== 'summary' && p !== 'world_info_before');
    const read = names(readOrder(list.map((part) => ({ part, on: true }))))!;
    expect(read[0]).toBe('world_info_before');
    expect(read[read.indexOf('memories') + 1]).toBe('summary');
  });

  it('is none when it is no list', () => {
    for (const v of [undefined, null, 'summary', { part: 'summary' }]) expect(readOrder(v)).toBeNull();
  });
});

it('an event that can change the order a chat uses is known', () => {
  const setting = (key: string) => changesPromptOrder({ kind: 'setting', payload: { key } } as never);
  expect(['prompt_parts_order', 'summary_auto_when_off', 'preset', 'connection'].every(setting)).toBe(true);
  expect(setting('max_tokens')).toBe(false);
  expect(changesPromptOrder({ kind: 'preset', payload: {} } as never)).toBe(true);
  expect(changesPromptOrder({ kind: 'chat', payload: {} } as never)).toBe(false);
});

describe('a change', () => {
  const at = (rows: PartRow[], p: Part) => names(rows)!.indexOf(p);

  it('moves a part before another, or to the end', () => {
    const up = moveBefore(builtIn(), 'summary', 'system_prompt');
    expect(names(up)!.slice(0, 3)).toEqual(['world_info_before', 'summary', 'system_prompt']);
    expect(at(moveBefore(up, 'summary', null), 'summary')).toBe(PARTS.length - 1);
    expect(moveBefore(up, 'summary', 'summary')).toBe(up);
    expect(up).toHaveLength(PARTS.length);
  });

  it('moves a part one place and stops at the ends', () => {
    expect(at(step(builtIn(), 'summary', -1), 'summary')).toBe(PARTS.indexOf('summary') - 1);
    expect(names(step(builtIn(), 'world_info_before', -1))).toEqual([...PARTS]);
    expect(names(step(builtIn(), 'post_history', 1))).toEqual([...PARTS]);
  });

  it('switches a part where it is', () => {
    const off = switchPart(builtIn(), 'summary', false);
    expect(names(off)).toEqual([...PARTS]);
    expect(off.filter((r) => !r.on).map((r) => r.part)).toEqual(['summary']);
  });
});
