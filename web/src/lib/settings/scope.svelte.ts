// SPDX-License-Identifier: AGPL-3.0-or-later
// One settings scope (user, preset:3, ...) as an editable view. Every save
// sends just the key that changed with the revision this view saw, so two
// tabs editing different keys never overwrite each other (rule 12). A
// conflict reloads the scope and says so.

import { ApiError, http, newOpId, qs } from '../api/http';
import type { Entry, ScopeView, SetResult, SettingEvent } from '../api/types';
import { app, errText } from '../app.svelte';

export class ScopeSettings {
  scope = $state('user');
  entries = $state<Record<string, Entry>>({});
  loaded = $state(false);

  constructor(scope = 'user') {
    this.scope = scope;
  }

  async load(scope = this.scope): Promise<void> {
    this.scope = scope;
    this.loaded = false;
    try {
      const v = await http.get<ScopeView>('/api/settings' + qs({ scope }));
      if (this.scope === scope) this.entries = v.entries;
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      this.loaded = true;
    }
  }

  /** Keeps this view current with saves from other tabs and devices. Call
   *  the returned function when the page goes away. */
  follow(): () => void {
    return app.onAnyEvent((e) => {
      if (e.kind !== 'setting') return;
      const p = e.payload as SettingEvent;
      if (p.scope !== this.scope) return;
      const have = this.entries[p.key]?.rev ?? 0;
      if (p.value === null) delete this.entries[p.key];
      else if (p.rev > have) this.entries[p.key] = { value: p.value, rev: p.rev } as Entry;
    });
  }

  get<T>(key: string, fallback: T): T {
    const v = this.entries[key]?.value;
    return v === undefined || v === null ? fallback : (v as T);
  }

  has(key: string): boolean {
    return key in this.entries;
  }

  /** Saves one key; `null` removes it so the value falls back to a wider scope. */
  async set(key: string, value: unknown): Promise<boolean> {
    const base_rev = this.entries[key]?.rev ?? 0;
    try {
      const r = await http.post<SetResult>('/api/settings', {
        op_id: newOpId(),
        changes: [{ scope: this.scope, key, value, base_rev }],
      });
      const rev = r.revs[0] ?? 0;
      if (value === null) delete this.entries[key];
      else this.entries[key] = { value, rev } as Entry;
      if (this.scope === 'user') await app.loadSettings();
      return true;
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') {
        app.toast('This setting was changed somewhere else. The current value is shown; change it again if needed.', 'info');
        await this.load();
      } else {
        app.toast(errText(e), 'error');
      }
      return false;
    }
  }
}

/** Number input values: empty means "not set". */
export function num(v: string): number | null {
  if (v.trim() === '') return null;
  const n = Number(v);
  return Number.isFinite(n) ? n : null;
}
