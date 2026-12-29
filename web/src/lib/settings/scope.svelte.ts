// SPDX-License-Identifier: AGPL-3.0-or-later
// One settings scope (user, preset:3, ...) as an editable view. Every save
// sends just the key that changed with the revision this view saw, so two
// tabs editing different keys never overwrite each other (rule 12). A
// conflict reloads the scope and says so.

import { t } from '../i18n/index.svelte';
import { ApiError, NetworkError, http, newOpId, qs } from '../api/http';
import type { Entry, ScopeView, SetResult, SettingEvent } from '../api/types';
import { app, errText } from '../app.svelte';
import { SettingRequests } from './heard';
import { Reworks } from './reworks';

export class ScopeSettings {
  scope = $state('user');
  entries = $state<Record<string, Entry>>({});
  loaded = $state(false);
  private readonly requests = new SettingRequests();
  private readonly reworks = new Reworks();

  constructor(scope = 'user') {
    this.scope = scope;
  }

  async load(scope = this.scope): Promise<void> {
    this.scope = scope;
    this.loaded = false;
    try {
      await this.requests.during(async (asked) => {
        const v = await http.get<ScopeView>('/api/settings' + qs({ scope }));
        if (this.scope === scope) this.entries = asked.loaded(scope, v.entries);
      });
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
      this.requests.hear(p);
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
  set(key: string, value: unknown): Promise<boolean> {
    return this.setAll({ [key]: value });
  }

  /** Saves several keys in one request: all of them or none. */
  async setAll(values: Record<string, unknown>): Promise<boolean> {
    return Array.isArray(await this.save(values));
  }

  /**
   * Like `setAll`, for an editor that has to know how it went: the new
   * revisions, `conflict` when a change made elsewhere is shown instead, or
   * null when nothing was saved. `base` holds the revisions the editor
   * started from, for keys that may have changed since.
   */
  save(values: Record<string, unknown>, base: Record<string, number> = {}): Promise<number[] | 'conflict' | null> {
    return this.send(this.scope, this.entries, values, base);
  }

  /**
   * Like `save`, for values worked out from the stored ones. It waits for the
   * earlier ones that change the same keys, and `change` gets what they left.
   */
  rework(change: (entries: Record<string, Entry>) => Record<string, unknown>, base: Record<string, number> = {}): Promise<number[] | 'conflict' | null> {
    const { scope } = this;
    return this.reworks.save(scope, this.entries, change, (values, from) => this.send(scope, from, values, base));
  }

  /** `from` holds the entries the values were made from. */
  private async send(scope: string, from: Record<string, Entry>, values: Record<string, unknown>, base: Record<string, number>): Promise<number[] | 'conflict' | null> {
    const keys = Object.keys(values);
    try {
      const r = await this.requests.during(async (asked) => {
        const r = await http.post<SetResult>('/api/settings', {
          op_id: newOpId(),
          changes: keys.map((key) => ({ scope, key, value: values[key], base_rev: base[key] ?? from[key]?.rev ?? 0 })),
        });
        // The view may have gone to another scope meanwhile (#959).
        if (this.scope === scope) keys.forEach((key, i) => asked.saved(scope, this.entries, key, values[key], r.revs[i] ?? 0));
        return r;
      });
      if (scope === 'user') await app.loadSettings();
      return r.revs;
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') {
        app.toast(t('shell.settingConflict.elsewhere'), 'info');
        if (this.scope === scope) await this.load();
        return 'conflict';
      }
      app.toast(saveErrText(e), 'error');
      return null;
    }
  }
}

// A settings page can be exact about what was lost: a change to make again.
function saveErrText(e: unknown): string {
  if (e instanceof NetworkError) return t('common.error.notSaved');
  if (e instanceof ApiError && e.mayHaveRun) return t('common.error.notConfirmed');
  return errText(e);
}

/** Number input values: empty means "not set". */
export function num(v: string): number | null {
  if (v.trim() === '') return null;
  const n = Number(v);
  return Number.isFinite(n) ? n : null;
}
