// SPDX-License-Identifier: AGPL-3.0-or-later

// Not written yet: the least that lets the spec run and fail on what it checks.

import { test } from '@playwright/test';

export const scenario = test;

export function problem(_steps: string[]): string | null {
  return null;
}

const step = async <T>(_what: string, body: () => T | Promise<T>): Promise<T> => body();
export { step as And, step as Given, step as Then, step as When };
