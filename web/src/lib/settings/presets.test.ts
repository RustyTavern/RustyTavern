// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { TOOL_FIELD, answeredTools, block, freeToolName, fromRows, groupPresets, members, move, promptOrder, readObject, stepTarget, switchSection, toRows, toolOf, withOrder, type Row } from './presets';

const p = (id: number, name: string, section = '') => ({ id, name, section, kind: 'instruct', rev: 1 });

describe('groupPresets', () => {
  it('puts presets in no section first, then sections by name', () => {
    const g = groupPresets([p(1, 'b', 'Roleplay'), p(2, 'a'), p(3, 'a', 'Assistant'), p(4, 'c', 'Roleplay')]);
    expect(g.map((x) => x.section)).toEqual(['', 'Assistant', 'Roleplay']);
    expect(g[2]!.items.map((x) => x.id)).toEqual([1, 4]);
  });
  it('searches names and sections', () => {
    const all = [p(1, 'Spicy', 'Roleplay'), p(2, 'Plain'), p(3, 'Coder', 'Assistant')];
    expect(groupPresets(all, 'role').flatMap((x) => x.items.map((i) => i.id))).toEqual([1]);
    expect(groupPresets(all, 'plain').flatMap((x) => x.items.map((i) => i.id))).toEqual([2]);
    expect(groupPresets(all, 'zzz')).toEqual([]);
  });
});

const doc = {
  prompts: [{ identifier: 'a' }, { identifier: 'b' }, { identifier: 'c' }, { identifier: 'd' }],
  prompt_order: [
    { character_id: 100000, order: [{ identifier: 'x', enabled: true }] },
    { character_id: 100001, order: [
      { identifier: 'a', enabled: true },
      { identifier: 'b', enabled: false },
      { identifier: 'c', enabled: true },
      { identifier: 'd', enabled: true, extra: 1 },
    ] },
  ],
};

const ids = (rows: Row[]) => rows.map((r) => (r.kind === 'entry' ? r.item.identifier : `[${r.section.name}]`));

describe('prompt rows', () => {
  const order = promptOrder(doc);
  const sections = [
    { id: 's1', name: 'S1', at: 'b' },
    { id: 's2', name: 'S2', at: 'd' },
    { id: 's3', name: 'Empty', at: null },
  ];
  const rows = toRows(order, sections);

  it('reads the shared order and places sections', () => {
    expect(order[1]).toEqual({ identifier: 'b', enabled: false });
    expect(ids(rows)).toEqual(['a', '[S1]', 'b', 'c', '[S2]', 'd', '[Empty]']);
    expect(block(rows, 1)).toEqual([1, 4]);
    expect(members(rows, 1).map((m) => m.identifier)).toEqual(['b', 'c']);
    expect(fromRows(rows).sections).toEqual(sections);
  });

  it('falls back to the prompts list without an order', () => {
    expect(promptOrder({ prompts: [{ identifier: 'q' }] })).toEqual([{ identifier: 'q', enabled: true }]);
  });

  it('moves an entry into and out of a section', () => {
    // a goes below the S1 header: it starts S1 now.
    let r = move(rows, 0, 2);
    expect(ids(r)).toEqual(['[S1]', 'a', 'b', 'c', '[S2]', 'd', '[Empty]']);
    expect(fromRows(r).sections[0]!.at).toBe('a');
    // d down past the empty section's header joins it.
    r = move(rows, 5, stepTarget(rows, 5, 1));
    expect(ids(r)).toEqual(['a', '[S1]', 'b', 'c', '[S2]', '[Empty]', 'd']);
    expect(fromRows(r).sections.map((s) => s.at)).toEqual(['b', null, 'd']);
  });

  it('moves a section with its entries, only between sections', () => {
    let r = move(rows, 4, stepTarget(rows, 4, -1));
    expect(ids(r)).toEqual(['a', '[S2]', 'd', '[S1]', 'b', 'c', '[Empty]']);
    // Dropped on an entry outside any section, it still lands after them.
    r = move(rows, 4, 0);
    expect(ids(r)).toEqual(['a', '[S2]', 'd', '[S1]', 'b', 'c', '[Empty]']);
    // Dropped inside another section, it lands after that section.
    r = move(rows, 1, 5);
    expect(ids(r)).toEqual(['a', '[S2]', 'd', '[S1]', 'b', 'c', '[Empty]']);
    expect(move(rows, 1, 2)).toBe(rows);
    expect(stepTarget(rows, 1, -1)).toBe(1);
  });

  it('switches a whole section and writes back to the same order list', () => {
    const r = switchSection(rows, 1, true);
    expect(members(r, 1).every((m) => m.enabled)).toBe(true);
    const out = withOrder(doc, fromRows(r).order) as { character_id: number; order: Record<string, unknown>[] }[];
    expect(out[0]).toEqual(doc.prompt_order[0]);
    expect(out[1]!.order.map((o) => o.enabled)).toEqual([true, true, true, true]);
    expect(out[1]!.order[3]!.extra).toBe(1);
  });
});

describe('tool entries', () => {
  const entry = (id: string, tool: unknown) => ({ identifier: id, [TOOL_FIELD]: tool });
  const prompts = [
    entry('a', { type: 'declare', tool: 'my_tool' }),
    entry('b', { type: 'call', tool: 'roll_dice' }),
    entry('c', { type: 'state', tool: 'my_tool_2' }),
    entry('d', { type: 'later', tool: 'x' }),
    { identifier: 'e', content: 'Hi' },
  ];
  it('are read when their type is known', () => {
    expect(prompts.map((p) => toolOf(p)?.type ?? null)).toEqual(['declare', 'call', 'state', null, null]);
    expect(answeredTools({ prompts })).toEqual(['my_tool', 'my_tool_2']);
  });
  it('get a name no other has', () => {
    expect(freeToolName({ prompts }, 'my_tool')).toBe('my_tool_3');
    expect(freeToolName({}, 'my_tool')).toBe('my_tool');
  });
  it('take only JSON objects', () => {
    expect(readObject(' ')).toEqual({});
    expect(readObject('{"a": 1}')).toEqual({ a: 1 });
    for (const bad of ['[1]', 'null', '{a', '3']) expect(readObject(bad)).toBeNull();
  });
});
