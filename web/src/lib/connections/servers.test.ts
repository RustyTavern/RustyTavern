// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import type { Connection } from '../api/types';
import { byServer, joinsWith, namesOf, switching } from './servers';

const c = (name: string, server_id: number, more: Partial<Connection> = {}) =>
  ({ name, server_id, base_url: 'http://a/', kind: 'openai', has_key: false, caps: {}, ...more }) as Connection;

describe('the profiles of a server', () => {
  it('stay together in the order of the list', () => {
    const list = [c('A', 2), c('B', 1), c('C', 2)];
    expect(byServer(list).map(namesOf)).toEqual(['A, C', 'B']);
  });

  it('join those of another one only at the same address, in the new style, with a key or without', () => {
    const chat = c('Chat', 9, { kind: 'openai_chat' });
    const list = [chat, c('Same', 1), c('Elsewhere', 2, { base_url: 'http://b/' }), c('Keyed', 3, { has_key: true }), c('Chat too', 4, { kind: 'openai_chat' })];
    expect(namesOf(joinsWith(list, chat, 'openai'))).toBe('Same');
  });

  it('switch models when they use more than the server holds', () => {
    const using = (max_loaded: number | undefined, ...models: string[]) => models.map((model) => c(model, 1, { caps: { router: true, model, max_loaded } as Connection['caps'] }));
    expect(switching(using(1, 'a', 'b', 'b'))).toEqual({ count: 1, used: 2 });
    expect(switching(using(2, 'a', 'b'))).toBeNull();
    expect(switching(using(1, 'a', 'a'))).toBeNull();
    expect(switching(using(undefined, 'a', 'b'))).toBeNull();
  });
});
