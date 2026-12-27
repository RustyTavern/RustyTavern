// SPDX-License-Identifier: AGPL-3.0-or-later
// One settings scope (user, preset:3, ...) as an editable view. Every save
// sends just the key that changed with the revision this view saw, so two
// tabs editing different keys never overwrite each other (rule 12). A
// conflict reloads the scope and says so.

import { t } from '../i18n/index.svelte';
import { ApiError, http, newOpId, qs } from '../api/http';
import type { Entry, ScopeView, SetResult, SettingEvent } from '../api/types';
import { app, errText } from '../app.svelte';

export class ScopeSettings {
  scope = $state('user');
  entries = $state<Record<string, Entry>>({});
  loaded = $state(false);
  /** The changes heard during each save that is on its way. */
  private readonly saving = new Set<SettingEvent[]>();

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
      for (const heard of this.saving) heard.push(p);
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
  async save(values: Record<string, unknown>, base: Record<string, number> = {}): Promise<number[] | 'conflict' | null> {
    const keys = Object.keys(values);
    const { scope } = this;
    const heard: SettingEvent[] = [];
    this.saving.add(heard);
    try {
      const r = await http.post<SetResult>('/api/settings', {
        op_id: newOpId(),
        changes: keys.map((key) => ({ scope, key, value: values[key], base_rev: base[key] ?? this.entries[key]?.rev ?? 0 })),
      });
      keys.forEach((key, i) => {
        const value = values[key];
        const rev = r.revs[i] ?? 0;
        // The event of this save can come before its answer, and later changes
        // from another tab with it. What they left is newer than the answer.
        // Revisions alone can't tell: they start again after a removal.
        if (heard.some((e) => e.key === key && e.rev === rev)) return;
        if (value === null) delete this.entries[key];
        else if (rev >= (this.entries[key]?.rev ?? 0)) this.entries[key] = { value, rev } as Entry;
      });
      if (this.scope === 'user') await app.loadSettings();
      return r.revs;
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') {
        app.toast(t('shell.settingConflict.elsewhere'), 'info');
        await this.load();
        return 'conflict';
      }
      app.toast(errText(e), 'error');
      return null;
    } finally {
      this.saving.delete(heard);
    }
  }
}

/** Number input values: empty means "not set". */
export function num(v: string): number | null {
  if (v.trim() === '') return null;
  const n = Number(v);
  return Number.isFinite(n) ? n : null;
}
