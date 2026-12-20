// SPDX-License-Identifier: AGPL-3.0-or-later
// The tab scope (ARCHITECTURE.md 6.4): "try this temperature in this tab
// only". Overrides live in this browser tab's session, per chat, and go out
// with each generation and prompt preview. They are never saved as
// settings unless the user saves them into a real scope.

const KEY = 'rt.tab_overrides';

type All = Record<string, Record<string, unknown>>;

function read(): All {
  try {
    return JSON.parse(sessionStorage.getItem(KEY) ?? '{}') as All;
  } catch {
    return {};
  }
}

class TabOverrides {
  all = $state<All>(read());

  get(chatId: number): Record<string, unknown> {
    return this.all[String(chatId)] ?? {};
  }

  /** `undefined` removes the override; `null` asks for the backend default. */
  set(chatId: number, key: string, value: unknown): void {
    const cur = { ...this.get(chatId) };
    if (value === undefined) delete cur[key];
    else cur[key] = value;
    if (Object.keys(cur).length) this.all[String(chatId)] = cur;
    else delete this.all[String(chatId)];
    sessionStorage.setItem(KEY, JSON.stringify(this.all));
  }

  clear(chatId: number): void {
    delete this.all[String(chatId)];
    sessionStorage.setItem(KEY, JSON.stringify(this.all));
  }

  /** The overrides to send, or undefined when this chat has none here. */
  forRequest(chatId: number): Record<string, unknown> | undefined {
    const o = this.get(chatId);
    return Object.keys(o).length ? { ...o } : undefined;
  }
}

export const tabOverrides = new TabOverrides();
