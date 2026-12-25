// SPDX-License-Identifier: AGPL-3.0-or-later
// The connection, preset and persona that all chats use, and the ones to pick
// from. Kept current with changes from other tabs and devices.

import { untrack } from 'svelte';
import { ApiError, http, newOpId } from '../api/http';
import type { Connection } from '../api/types';
import { app, errText } from '../app.svelte';
import { t } from '../i18n/index.svelte';
import { REPLY_KINDS, type PresetInfo } from './picked.svelte';
import { ScopeSettings } from './scope.svelte';

interface Persona {
  id: number;
  name: string;
  is_default: boolean;
  rev: number;
}

interface Lists {
  connections: Connection[];
  presets: PresetInfo[];
  personas: Persona[];
}

export class InUseNow {
  /** Null until they are here. */
  lists = $state.raw<Lists | null>(null);
  failed = $state(false);

  private asked = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  /** A connection can have a preset of its own, which wins. */
  private ofConnection = new ScopeSettings('');

  private readonly picked = $derived(app.userSettings['connection']?.value);
  /** The one replies use: the one picked, else the first. Undefined when the one picked is gone. */
  readonly connection = $derived.by(() => {
    const all = this.lists?.connections ?? [];
    return typeof this.picked === 'number' ? all.find((c) => c.id === this.picked) : all[0];
  });
  readonly preset = $derived(this.find(app.userSettings['preset']?.value));
  /** The preset that is used instead, because the connection has it. */
  readonly closerPreset = $derived.by(() => {
    if (this.ofConnection.scope !== `connection:${this.connection?.id}`) return undefined;
    const own = this.find(this.ofConnection.entries['preset']?.value);
    return own?.id === this.preset?.id ? undefined : own;
  });
  readonly persona = $derived(this.lists?.personas.find((p) => p.is_default));

  private find(id: unknown): PresetInfo | undefined {
    return this.lists?.presets.find((p) => p.id === id);
  }

  /** Call while a component is made, and the returned function when it goes away. */
  start(): () => void {
    void this.load();
    $effect(() => {
      const id = this.connection?.id;
      if (id !== undefined) void untrack(() => this.ofConnection.load(`connection:${id}`));
    });
    const stops = [
      this.ofConnection.follow(),
      app.onAnyEvent((e) => {
        if (!['connection', 'preset', 'persona', 'copy'].includes(e.kind)) return;
        // One change can send several events.
        clearTimeout(this.timer);
        this.timer = setTimeout(() => void this.load(), 50);
      }),
    ];
    return () => {
      stops.forEach((stop) => stop());
      clearTimeout(this.timer);
    };
  }

  async load(): Promise<void> {
    const mine = ++this.asked;
    try {
      const [connections, presets, personas] = await Promise.all([
        http.get<Connection[]>('/api/connections'),
        http.get<PresetInfo[]>('/api/presets'),
        http.get<Persona[]>('/api/personas'),
      ]);
      if (mine !== this.asked) return;
      this.lists = { connections, presets: presets.filter((p) => REPLY_KINDS.includes(p.kind)), personas };
      this.failed = false;
    } catch {
      if (mine === this.asked) this.failed = true;
    }
  }

  async pickPersona(id: number): Promise<void> {
    const p = this.lists?.personas.find((x) => x.id === id);
    if (!p) return;
    try {
      await http.post(`/api/personas/${id}/update`, { op_id: newOpId(), base_rev: p.rev, is_default: true });
    } catch (e) {
      const conflict = e instanceof ApiError && e.code === 'conflict';
      app.toast(conflict ? t('settings.personas.conflict') : errText(e), conflict ? 'info' : 'error');
    }
    await this.load();
  }
}
