// SPDX-License-Identifier: AGPL-3.0-or-later
// The place whose settings a page changes: all chats, a connection or a
// preset. Holds what that place stores and what applies around it. The latter
// is the server's answer, by the rules replies use.

import { http, qs } from '../api/http';
import type { Connection, SettingEvent, SettingsInUse } from '../api/types';
import { app, errText } from '../app.svelte';
import type { PresetSummary } from './presets';
import { ScopeSettings } from './scope.svelte';

export interface PresetInfo extends PresetSummary {
  has_order: boolean;
}

/** The kinds of preset that give a reply its values. */
export const REPLY_KINDS = ['generation', 'text_completion', 'chat_completion'];

export class Picked {
  /** `user`, `connection:3` or `preset:3`. */
  place = $state('user');
  /** A new one for each pick, so a save on its way lands where it was made. */
  settings = $state.raw(new ScopeSettings('user'));
  presets = $state.raw<PresetInfo[]>([]);
  connections = $state.raw<Connection[]>([]);
  inUse = $state.raw<SettingsInUse | null>(null);
  /** The settings of the picked place are here. */
  ready = $state(false);

  private asked = 0;
  private unfollow: (() => void) | undefined;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private listsChanged = false;

  readonly all = $derived(this.place === 'user');
  /** The picked preset, if one is. */
  readonly preset = $derived(this.presets.find((p) => this.place === `preset:${p.id}`));

  /** Call the returned function when the page goes away. */
  start(place = 'user'): () => void {
    void this.lists();
    void this.pick(place);
    const stop = app.onAnyEvent((e) => {
      if (e.kind === 'preset' || e.kind === 'connection') this.listsChanged = true;
      else if (e.kind !== 'setting' || !/^(user$|connection:|preset:)/.test((e.payload as SettingEvent).scope)) return;
      // One save can send several events.
      clearTimeout(this.timer);
      this.timer = setTimeout(() => void this.follow(), 50);
    });
    return () => {
      stop();
      this.unfollow?.();
      clearTimeout(this.timer);
    };
  }

  async pick(place: string): Promise<void> {
    const settings = new ScopeSettings(place);
    this.place = place;
    this.settings = settings;
    this.ready = false;
    this.inUse = null;
    this.unfollow?.();
    this.unfollow = settings.follow();
    await Promise.all([settings.load(), this.ask()]);
    if (this.settings === settings) this.ready = true;
  }

  private async follow(): Promise<void> {
    if (this.listsChanged) {
      this.listsChanged = false;
      // A place that was deleted has nothing left to change.
      if ((await this.lists()) && !this.exists(this.place)) return this.pick('user');
    }
    await this.ask();
  }

  private exists(place: string): boolean {
    return place === 'user' || [...this.presets.map((p) => `preset:${p.id}`), ...this.connections.map((c) => `connection:${c.id}`)].includes(place);
  }

  private async lists(): Promise<boolean> {
    try {
      const [presets, connections] = await Promise.all([http.get<PresetInfo[]>('/api/presets'), http.get<Connection[]>('/api/connections')]);
      this.presets = presets.filter((p) => REPLY_KINDS.includes(p.kind));
      this.connections = connections;
      return true;
    } catch (e) {
      app.toast(errText(e), 'error');
      return false;
    }
  }

  private async ask(): Promise<void> {
    const mine = ++this.asked;
    try {
      const v = await http.get<SettingsInUse>('/api/settings/in-use' + qs({ scope: this.place }));
      if (mine === this.asked) this.inUse = v;
    } catch (e) {
      if (mine === this.asked) app.toast(errText(e), 'error');
    }
  }
}
