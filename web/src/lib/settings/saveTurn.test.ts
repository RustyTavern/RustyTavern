// SPDX-License-Identifier: AGPL-3.0-or-later
import { expect, test } from 'vitest';
import { SaveTurn } from './saveTurn';

/** A setting on a server that refuses a save from an old revision. */
function setting() {
  const server = { value: null as unknown, rev: 0 };
  const page = { rev: 0 };
  const bases: number[] = [];
  const turn = new SaveTurn(
    () => page.rev,
    async (value, base) => {
      bases.push(base);
      await Promise.resolve();
      if (base !== server.rev) return 'conflict';
      server.value = value;
      page.rev = ++server.rev;
      return server.rev;
    },
  );
  return { server, page, bases, turn };
}

test('quick saves follow each other, and the last one stays', async () => {
  const s = setting();
  await Promise.all([s.turn.save(1), s.turn.save(2), s.turn.save(3)]);
  expect(s.server).toEqual({ value: 3, rev: 3 });
  expect(s.bases).toEqual([0, 1, 2]);
});

test('a change made elsewhere is not overwritten, also not by the save after it', async () => {
  const s = setting();
  s.server.value = 'theirs';
  s.server.rev = 1;
  await Promise.all([s.turn.save('mine'), s.turn.save(null)]);
  expect(s.server.value).toBe('theirs');
  // Once the page shows theirs, the next save starts from it.
  s.page.rev = 1;
  await s.turn.save('mine');
  expect(s.server.value).toBe('mine');
});

test('a change that comes in right after a save is not overwritten by the one that waited', async () => {
  // The page hears of the other change before the save it made is answered.
  const server = { rev: 0 };
  let shown = 0;
  const bases: number[] = [];
  const turn = new SaveTurn(
    () => shown,
    async (_, base) => {
      bases.push(base);
      if (base !== server.rev) return 'conflict';
      const mine = ++server.rev;
      if (mine === 1) shown = ++server.rev;
      return mine;
    },
  );
  const saves = [turn.save('a'), turn.save('b')];
  expect(await Promise.all(saves)).toEqual([1, 'conflict']);
  expect(bases).toEqual([0, 1]);
});
