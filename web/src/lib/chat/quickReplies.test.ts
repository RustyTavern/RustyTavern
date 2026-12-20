// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import type { Entry } from '../api/types';
import { KEY_PREFIX, buttonsOf, moved, newKey, nextOrder, offered } from './quickReplies';

const entry = (value: unknown, rev = 1): Entry => ({ value, rev }) as Entry;

const scope: Record<string, Entry> = {
  'quick_reply.b': entry({ label: 'Wave', text: '*waves*', order: 1, send: true }, 4),
  'quick_reply.a': entry({ label: 'Go on', text: '/continue', order: 0 }),
  'quick_reply.c': entry({ label: 'Dice', text: '/setvar key=hp {{roll:d20}}', order: 2, origin: 'st', set: 'Tools' }),
  'quick_reply.d': entry({ label: '', text: 'Note to self\nsecond line', order: 3, send: false, hidden: true }),
  'quick_reply.bad': entry('not an object'),
  'sampler.temperature': entry(0.7),
};

describe('buttonsOf', () => {
  const buttons = buttonsOf(scope, 'chat', 'chat:5');

  it('takes only quick reply keys, in order, with their revisions', () => {
    expect(buttons.map((b) => b.key)).toEqual(['quick_reply.a', 'quick_reply.b', 'quick_reply.c', 'quick_reply.d']);
    expect(buttons[1]!.rev).toBe(4);
    expect(buttons.every((b) => b.scope === 'chat:5' && b.level === 'chat')).toBe(true);
  });

  it('marks what can run', () => {
    expect(buttons[0]!.state).toEqual({ runnable: true, command: true });
    expect(buttons[1]!.state).toEqual({ runnable: true, command: false });
    expect(buttons[2]!.state.runnable).toBe(false);
  });

  it('fills in defaults: sending, and a label from the text', () => {
    expect(buttons[0]!.reply.send).toBe(true);
    expect(buttons[3]!.reply.send).toBe(false);
    expect(buttons[3]!.reply.label).toBe('Note to self');
  });
});

describe('offered', () => {
  const buttons = buttonsOf(scope, 'chat', 'chat:5');

  it('leaves out buttons that cannot run and hidden ones, and keeps them stored', () => {
    expect(offered(buttons).map((b) => b.reply.label)).toEqual(['Go on', 'Wave']);
    expect(buttons.find((b) => b.key === 'quick_reply.c')!.reply.text).toBe('/setvar key=hp {{roll:d20}}');
  });

  it('leaves out a command that is not built in, such as an imported /bgcol', () => {
    const imported = buttonsOf({ 'quick_reply.x': entry({ label: 'Colour', text: '/bgcol', order: 0, origin: 'st' }) }, 'global', 'user');
    expect(imported).toHaveLength(1);
    expect(offered(imported)).toEqual([]);
    expect(imported[0]!.state).toEqual({ runnable: false, reason: 'There is no command /bgcol.' });
  });
});

describe('ordering', () => {
  const buttons = buttonsOf(scope, 'global', 'user');

  it('puts a new button last', () => {
    expect(nextOrder(buttons)).toBe(4);
    expect(nextOrder([])).toBe(0);
  });

  it('moves by changing only the two buttons involved', () => {
    expect(moved(buttons, 'quick_reply.b', -1)).toEqual([
      { key: 'quick_reply.b', order: 0 },
      { key: 'quick_reply.a', order: 1 },
    ]);
    expect(moved(buttons, 'quick_reply.a', -1)).toEqual([]);
    expect(moved(buttons, 'quick_reply.d', 1)).toEqual([]);
  });

  it('spreads out equal order values so a move shows', () => {
    const same = buttonsOf({ 'quick_reply.x': entry({ label: 'x', text: 'x', order: 0 }), 'quick_reply.y': entry({ label: 'y', text: 'y', order: 0 }) }, 'global', 'user');
    expect(moved(same, 'quick_reply.y', -1)).toEqual([{ key: 'quick_reply.x', order: 1 }]);
  });
});

describe('newKey', () => {
  it('makes a valid settings key', () => {
    const key = newKey();
    expect(key.startsWith(KEY_PREFIX)).toBe(true);
    expect(key).toMatch(/^[a-z0-9_.-]{1,200}$/);
    expect(newKey(() => 0.999999)).toBe(KEY_PREFIX + 'zzzzzzzzzz');
  });
});
