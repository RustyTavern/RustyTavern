// SPDX-License-Identifier: AGPL-3.0-or-later
// The quick replies one chat shows: global ones, then the character's (or
// the group's), then the chat's own. Global and chat settings are already
// kept current by sync events; the character or group scope is loaded and
// followed here.

import { http, newOpId } from '../api/http';
import type { ImportQuickReplies, QuickRepliesImported, QuickReply } from '../api/types';
import { app } from '../app.svelte';
import { t } from '../i18n/index.svelte';
import { ScopeSettings } from '../settings/scope.svelte';
import type { ChatState } from './chat.svelte';
import { buttonsOf, moved, newKey, nextOrder, offered, type Button, type Level } from './quickReplies';

export interface LevelInfo {
  level: Level;
  scope: string;
  title: string;
}

export class ChatQuickReplies {
  private readonly chat: ChatState;
  private readonly mid = new ScopeSettings('user');
  private midLoaded = '';
  private unfollow: (() => void) | undefined;

  constructor(chat: ChatState) {
    this.chat = chat;
  }

  /** The character of a solo chat or the group of a group chat, when there is one. */
  private get midLevel(): LevelInfo | null {
    if (this.chat.kind === 'group') {
      return this.chat.groupId === null ? null : { level: 'character', scope: `group:${this.chat.groupId}`, title: t('chat.quickReplies.thisGroup') };
    }
    const m = this.chat.activeMembers[0];
    return m ? { level: 'character', scope: `character:${m.character_id}`, title: m.name } : null;
  }

  get levels(): LevelInfo[] {
    const mid = this.midLevel;
    return [
      { level: 'global', scope: 'user', title: t('chat.quickReplies.everywhere') },
      ...(mid ? [mid] : []),
      { level: 'chat', scope: this.chat.scope, title: t('chat.quickReplies.thisChat') },
    ];
  }

  /** Loads the character or group scope when it changes. Call from an effect; returns its cleanup. */
  watch(): () => void {
    const scope = this.midLevel?.scope ?? '';
    if (scope && scope !== this.midLoaded) {
      this.midLoaded = scope;
      void this.mid.load(scope);
    }
    this.unfollow ??= this.mid.follow();
    return () => {
      this.unfollow?.();
      this.unfollow = undefined;
    };
  }

  of(level: Level): Button[] {
    if (level === 'global') return buttonsOf(app.userSettings, 'global', 'user');
    if (level === 'chat') return buttonsOf(this.chat.settings, 'chat', this.chat.scope);
    const mid = this.midLevel;
    return mid && this.mid.scope === mid.scope ? buttonsOf(this.mid.entries, 'character', mid.scope) : [];
  }

  /** Every button, widest scope first. */
  get all(): Button[] {
    return [...this.of('global'), ...this.of('character'), ...this.of('chat')];
  }

  /** The buttons the message box shows. */
  get visible(): Button[] {
    return offered(this.all);
  }

  /** Saves one button's key, or removes it with `null`. False when it was not saved. */
  async save(level: Level, key: string, value: QuickReply | null): Promise<boolean> {
    if (level === 'global') {
      await app.setUserSetting(key, value);
      const now = app.userSettings[key]?.value;
      const saved = value === null ? now === undefined : JSON.stringify(now) === JSON.stringify(value);
      if (!saved) app.toast(t('chat.quickReplies.notSaved'), 'error');
      return saved;
    }
    if (level === 'chat') {
      try {
        await this.chat.setSetting(key, value);
        return true;
      } catch (e) {
        app.toast(e instanceof Error ? e.message : String(e), 'error');
        return false;
      }
    }
    return this.mid.set(key, value);
  }

  add(level: Level, reply: Omit<QuickReply, 'order'>): Promise<boolean> {
    return this.save(level, newKey(), { ...reply, order: nextOrder(this.of(level)) });
  }

  async move(b: Button, dir: -1 | 1): Promise<void> {
    const buttons = this.of(b.level);
    for (const c of moved(buttons, b.key, dir)) {
      const cur = buttons.find((x) => x.key === c.key)!;
      if (!(await this.save(b.level, c.key, { ...cur.reply, order: c.order }))) return;
    }
  }

  /** Adds a SillyTavern Quick Reply set to one level. Nothing in it is run. */
  async importSet(level: Level, set: unknown, name: string): Promise<QuickRepliesImported> {
    const info = this.levels.find((l) => l.level === level)!;
    const body: ImportQuickReplies = { op_id: newOpId(), scope: info.scope, set, name };
    const r = await http.post<QuickRepliesImported>('/api/quick-replies/import', body);
    // Events bring the new keys in; these loads cover a page whose events are behind.
    if (level === 'global') await app.loadSettings();
    else if (level === 'chat') await this.chat.loadSettings();
    else await this.mid.load();
    return r;
  }
}
