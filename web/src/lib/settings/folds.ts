// SPDX-License-Identifier: AGPL-3.0-or-later
// Which folds of the settings pages are open. A choice of the device, like
// the groups of the chat list.

const KEY = 'rt.folds';

function read(): string[] {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? '[]') as unknown;
    return Array.isArray(v) ? v.filter((x) => typeof x === 'string') : [];
  } catch {
    return [];
  }
}

export const foldOpen = (id: string): boolean => read().includes(id);

export function keepFold(id: string, open: boolean): void {
  const others = read().filter((x) => x !== id);
  localStorage.setItem(KEY, JSON.stringify(open ? [...others, id] : others));
}
