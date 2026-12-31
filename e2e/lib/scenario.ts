// SPDX-License-Identifier: AGPL-3.0-or-later

// Acceptance criteria as tests (docs/development.md, "Test first"). A
// scenario is a Playwright test whose steps are Given, When and Then, in the
// words of the issue. The steps are in the report and in the trace.

import { test } from '@playwright/test';

export type Word = 'Given' | 'When' | 'Then' | 'And';

const ORDER = ['Given', 'When', 'Then'] as const;

/**
 * What is wrong with these steps, or null. One Given, one When, one Then, in
 * that order, each followed by any number of And: a second When is a second
 * behavior and belongs in a scenario of its own. While a scenario still
 * runs (`ended` false), steps that have not come yet are not missed.
 */
export function problem(steps: readonly Word[], ended = true): string | null {
  let next = 0;
  for (const word of steps) {
    if (word === 'And' && next > 0) continue;
    if (word !== 'And' && ORDER.indexOf(word) < next) return `A scenario has one ${word}. Use And, or write a second scenario.`;
    if (word !== ORDER[next]) return `This scenario needs a ${ORDER[next]} before "${word}".`;
    next += 1;
  }
  return ended && next < ORDER.length ? `This scenario needs a ${ORDER[next]}.` : null;
}

const taken = new WeakMap<object, Word[]>();

function step(word: Word) {
  return async <T>(what: string, body: () => T | Promise<T>): Promise<T> => {
    const info = test.info();
    const steps = [...(taken.get(info) ?? []), word];
    const wrong = problem(steps, false);
    if (wrong) throw new Error(wrong);
    taken.set(info, steps);
    return test.step(`${word} ${what}`, body);
  };
}

export const Given = step('Given');
export const When = step('When');
export const Then = step('Then');
export const And = step('And');

/** `test`, except that it fails when a Given, When or Then is missing. */
export const scenario = test.extend<{ wholeScenario: void }>({
  wholeScenario: [
    async ({}, use, info) => {
      await use();
      // A scenario that failed or was skipped stopped early for its own reason.
      if (info.status !== 'passed') return;
      const wrong = problem(taken.get(info) ?? []);
      if (wrong) throw new Error(wrong);
    },
    { auto: true },
  ],
});
