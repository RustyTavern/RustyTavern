<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The connection and preset a chat replies with, and where each comes from
     (GEN-07). The dialog sets them for this chat, its character or group, or
     as the default; the most specific one wins. Each change saves one key
     with the revision it saw (rule 12). -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import { onMount } from 'svelte';
  import { modal } from '../../lib/ui/modal.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, http, newOpId, qs } from '../../lib/api/http';
  import type { ChatConnection, Connection, Entry, LockSource, ScopeView, SetResult } from '../../lib/api/types';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { REPLY_KINDS } from '../../lib/settings/picked.svelte';
  import { connectionInfo } from '../../lib/chat/connection.svelte';
  import { t } from '../../lib/i18n/index.svelte';

  let { chat }: { chat: ChatState } = $props();

  interface Preset {
    id: number;
    kind: string;
    name: string;
  }

  const info = $derived(connectionInfo.get(chat.id));
  const choice = $derived(info?.connection ?? null);
  let open = $state(false);
  let connections = $state<Connection[]>([]);
  let presets = $state<Preset[]>([]);
  /** The `connection` and `preset` entries stored in each scope. */
  let stored = $state<Record<string, Record<string, Entry>>>({});

  function sourceText(from: LockSource): string {
    switch (from) {
      case 'request': return t('chat.connection.from.request');
      case 'chat': return t('chat.connection.from.chat');
      case 'group': return t('chat.connection.from.group');
      case 'character': return t('chat.connection.from.character');
      case 'connection': return t('chat.connection.from.connection');
      case 'user': return t('chat.connection.from.user');
      case 'fallback': return t('chat.connection.from.fallback');
    }
  }

  function scopeTitle(scope: string): string {
    const kind = scope.split(':')[0];
    if (kind === 'chat') return t('chat.connection.scope.chat');
    if (kind === 'character') return t('chat.connection.scope.character');
    if (kind === 'group') return t('chat.connection.scope.group');
    return t('chat.connection.scope.user');
  }

  async function refresh() {
    await connectionInfo.load(chat.id);
  }

  onMount(() => {
    void refresh();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const stop = app.onAnyEvent((e) => {
      if (!['setting', 'connection', 'preset', 'trash'].includes(e.kind)) return;
      clearTimeout(timer);
      timer = setTimeout(() => {
        void refresh();
        if (open) void loadDialog();
      }, 100);
    });
    return () => {
      clearTimeout(timer);
      stop();
    };
  });

  async function loadDialog() {
    try {
      const fresh = await connectionInfo.load(chat.id);
      const scopes = fresh?.scopes ?? [];
      const [c, p, ...views] = await Promise.all([
        http.get<Connection[]>('/api/connections'),
        http.get<Preset[]>('/api/presets'),
        ...scopes.map((scope) => http.get<ScopeView>('/api/settings' + qs({ scope }))),
      ]);
      connections = c;
      presets = p.filter((x) => REPLY_KINDS.includes(x.kind));
      stored = Object.fromEntries(views.map((v) => [v.scope, v.entries]));
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  function show() {
    open = true;
    void loadDialog();
  }

  function current(scope: string, key: string): string {
    const v = stored[scope]?.[key]?.value;
    return typeof v === 'number' ? String(v) : '';
  }

  async function save(scope: string, key: 'connection' | 'preset', raw: string) {
    const value = raw === '' ? null : Number(raw);
    const base_rev = stored[scope]?.[key]?.rev ?? 0;
    try {
      await http.post<SetResult>('/api/settings', { op_id: newOpId(), changes: [{ scope, key, value, base_rev }] });
      if (scope === 'user') await app.loadSettings();
      if (scope === chat.scope) await chat.loadSettings();
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') app.toast(t('shell.settingConflict.elsewhere'), 'info');
      else app.toast(errText(e), 'error');
    }
    await loadDialog();
  }

  /** Names a stored id even when it is no longer in the list. */
  function missing(list: { id: number }[], id: string): boolean {
    return id !== '' && !list.some((x) => String(x.id) === id);
  }
</script>

{#if info}
  <button
    class={{ conn: true, gone: choice !== null && !choice.available }}
    onclick={show}
    title={t('chat.connection.hint')}
    aria-label={t('chat.connection.label')}
    data-testid="chat-connection"
  >
    {#if choice}
      <span class="name">{choice.name ?? t('chat.connection.unnamed', { id: choice.id })}</span>
      <span class="muted from">{choice.available ? sourceText(choice.from) : t('chat.connection.deleted')}</span>
    {:else}
      <span class="muted">{t('chat.connection.none')}</span>
    {/if}
  </button>
{/if}

{#if open && info}
  <div class="modal" {@attach modal(() => (open = false))} role="dialog" aria-modal="true" aria-labelledby="cc-title">
    <div class="dialog">
      <header>
        <h2 id="cc-title">{t('chat.connection.title')}</h2>
        <button class="icon" onclick={() => (open = false)} aria-label={t('common.action.close')}>✕</button>
      </header>
      <p class="muted small">{t('chat.connection.intro')}</p>
      {#if choice}
        <p class="now" data-testid="chat-connection-now">
          {t('chat.connection.uses', { name: choice.name ?? String(choice.id), from: sourceText(choice.from) })}
          {#if info.preset}<br />{t('chat.connection.presetUses', { name: info.preset.name, from: sourceText(info.preset.from) })}{/if}
        </p>
      {/if}
      {#each [...info.scopes].reverse() as scope (scope)}
        <fieldset>
          <legend>{scopeTitle(scope)}</legend>
          <label>
            <span>{t('chat.connection.connection')}</span>
            <Select
              value={current(scope, 'connection')}
              label={t('chat.connection.connectionFor', { scope: scopeTitle(scope) })}
              options={[
                { value: '', label: scope === 'user' ? t('chat.connection.firstInList') : t('chat.connection.notSet') },
                ...connections.map((c) => ({ value: String(c.id), label: c.name })),
                ...(missing(connections, current(scope, 'connection')) ? [{ value: current(scope, 'connection'), label: t('chat.connection.deletedOption') }] : [])
              ]}
              onchange={(v) => save(scope, 'connection', v)}
            />
          </label>
          <label>
            <span>{t('chat.connection.preset')}</span>
            <Select
              value={current(scope, 'preset')}
              label={t('chat.connection.presetFor', { scope: scopeTitle(scope) })}
              options={[
                { value: '', label: t('chat.connection.notSet') },
                ...presets.map((p) => ({ value: String(p.id), label: p.name })),
                ...(missing(presets, current(scope, 'preset')) ? [{ value: current(scope, 'preset'), label: t('chat.connection.deletedPreset') }] : [])
              ]}
              onchange={(v) => save(scope, 'preset', v)}
            />
          </label>
        </fieldset>
      {/each}
    </div>
  </div>
{/if}

<style>
  .conn { display: flex; gap: 4px; align-items: baseline; font-size: var(--text-sm); padding: 2px 8px; border-radius: var(--radius-pill); border: 1px solid var(--border); background: none; color: inherit; max-width: 220px; overflow: hidden; white-space: nowrap; }
  .conn .name { overflow: hidden; text-overflow: ellipsis; }
  .conn .from { font-size: var(--text-xs); }
  .conn.gone { border-color: var(--danger); }
  @media (max-width: 480px) { .conn .from { display: none; } }
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(480px, 100%); max-height: 90%; overflow-y: auto; display: grid; grid-template-columns: minmax(0, 1fr); gap: 10px; }
  header { display: flex; align-items: center; }
  h2 { margin: 0; font-size: var(--text-xl); flex: 1; }
  .small { font-size: var(--text-sm); margin: 0; }
  .now { margin: 0; font-size: var(--text-md); overflow-wrap: anywhere; }
  fieldset { border: 1px solid var(--border); border-radius: var(--radius-md); display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; padding: 8px; min-width: 0; }
  legend { font-size: var(--text-md); }
  label { display: grid; grid-template-columns: minmax(0, 1fr); align-content: start; gap: 2px; font-size: var(--text-sm); }
</style>
