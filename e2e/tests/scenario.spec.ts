// SPDX-License-Identifier: AGPL-3.0-or-later

// lib/scenario.ts, which holds the Given/When/Then of a scenario together.

import { expect, test } from '@playwright/test';
import { And, Given, problem, scenario, Then, When } from '../lib/scenario.ts';

test('a whole scenario has nothing wrong with it', () => {
  expect(problem(['Given', 'When', 'Then'])).toBeNull();
  expect(problem(['Given', 'And', 'When', 'And', 'Then', 'And', 'And'])).toBeNull();
});

test('a missing or misplaced step is named', () => {
  expect(problem([])).toContain('needs a Given');
  expect(problem(['When', 'Then'])).toContain('needs a Given');
  expect(problem(['And', 'Given', 'When', 'Then'])).toContain('needs a Given');
  expect(problem(['Given', 'Then'])).toContain('needs a When');
  expect(problem(['Given', 'When'])).toContain('needs a Then');
  expect(problem(['Given', 'Given', 'When', 'Then'])).toContain('one Given');
  expect(problem(['Given', 'When', 'Then', 'When', 'Then'])).toContain('one When');
});

scenario('steps run in order and hand on what they return', async () => {
  const ran: string[] = [];
  const two = await Given('a number', () => {
    ran.push('given');
    return 2;
  });
  const four = await When('it is doubled', async () => {
    ran.push('when');
    return two * 2;
  });
  await Then('the result is known', () => expect(four).toBe(4));
  await And('every step ran once', () => expect(ran).toEqual(['given', 'when']));
});

test('a step out of order does not run', async () => {
  let ran = false;
  await Given('a start', () => {});
  const error = await Then('a check before anything happened', () => void (ran = true)).then(() => null, (e: Error) => e);
  expect(error?.message).toContain('needs a When');
  expect(ran).toBe(false);
});

// Expected to fail: Playwright reports an error here if it passes.
scenario.fail('a scenario that stops before its Then fails', async () => {
  await Given('a start', () => {});
  await When('nothing is checked after it', () => {});
});
