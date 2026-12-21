// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import type { Entry } from '../api/types';
import { moved, newKey, nextOrder, scriptsOf, shown, trimLines, withFlag } from './regex';

const entry = (value: unknown, rev = 1): Entry => ({ value, rev }) as Entry;

describe('regex scripts', () => {
  it('lists scripts in run order and leaves other keys out', () => {
    const list = scriptsOf({
      'regex_script.b': entry({ pattern: 'b', order: 1 }),
      'regex_script.a': entry({ pattern: 'a', order: 1 }),
      'regex_script.c': entry({ pattern: 'c', order: 0, enabled: false }),
      'regex_script.bad': entry({ name: 'no pattern' }),
      'quick_reply.x': entry({ pattern: 'x' }),
    });
    expect(list.map((s) => s.key)).toEqual(['regex_script.c', 'regex_script.a', 'regex_script.b']);
    expect(list[0]!.script.enabled).toBe(false);
    expect(list[1]!.script.enabled).toBe(true);
    expect(list[1]!.script.flags).toBe('');
    expect(nextOrder(list)).toBe(2);
    expect(nextOrder([])).toBe(0);
  });

  it('moves a script by saving only the order values that change', () => {
    const list = scriptsOf({
      'regex_script.a': entry({ pattern: 'a', order: 0 }),
      'regex_script.b': entry({ pattern: 'b', order: 1 }),
      'regex_script.c': entry({ pattern: 'c', order: 2 }),
    });
    expect(moved(list, 'regex_script.c', -1)).toEqual([
      { key: 'regex_script.c', order: 1 },
      { key: 'regex_script.b', order: 2 },
    ]);
    expect(moved(list, 'regex_script.a', -1)).toEqual([]);
    const same = scriptsOf({
      'regex_script.a': entry({ pattern: 'a', order: 0 }),
      'regex_script.b': entry({ pattern: 'b', order: 0 }),
    });
    expect(moved(same, 'regex_script.a', 1)).toEqual([{ key: 'regex_script.a', order: 1 }]);
  });

  it('builds keys, flags and the shown pattern', () => {
    expect(newKey(() => 0.5)).toMatch(/^regex_script\.[a-z0-9]{10}$/);
    expect(withFlag('i', 'g', true)).toBe('gi');
    expect(withFlag('gi', 'g', false)).toBe('i');
    expect(withFlag('gu', 's', true)).toBe('gsu');
    expect(shown({ pattern: 'a/b', flags: 'g' } as never)).toBe('/a/b/g');
    expect(trimLines('*\n\n_')).toEqual(['*', '_']);
  });
});
