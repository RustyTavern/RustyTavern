<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The summary settings (#875): a chat's, or without `chat` the ones for all
     chats. A chat shows the value in use, marks its own and can drop them. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import KeepNewest from './KeepNewest.svelte';
  import Select from '../ui/Select.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http } from '../../lib/api/http';
  import type { Connection } from '../../lib/api/types';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { keepNewest } from '../../lib/chat/summary.svelte';
  import { DEFAULT_MAX_TOKENS, inUse, toStore, type SummaryKey, type SummarySettings } from '../../lib/chat/summarySettings';
  import { t } from '../../lib/i18n/index.svelte';

  let { chat }: { chat?: ChatState } = $props();

  const NEWEST = 'history_keep_newest';
  type Texts = 'summary_template' | 'summary_prompt';
  type Counts = 'summary_keep_recent' | 'summary_depth' | 'summary_max_tokens' | 'summary_auto_every' | 'summary_auto_idle';
  type Switches = 'summary_hide' | 'summary_auto_when_off' | 'summary_auto_save';

  // The answer given with the switch in the prompt order can also be a
  // connection's or a preset's, which the chat's summary knows.
  const now = $derived({
    ...inUse(chat?.settings ?? {}, app.userSettings),
    ...(chat?.summary.loaded && !('summary_auto_when_off' in chat.settings) ? { summary_auto_when_off: chat.summary.autoWhenOff } : {}),
  });
  const newest = $derived(chat ? chat.summary.keepNewest : keepNewest(app.userSettings[NEWEST]?.value));

  let connections = $state.raw<Connection[]>([]);
  onMount(async () => {
    try {
      connections = await http.get<Connection[]>('/api/connections');
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  });

  async function store(key: string, value: unknown): Promise<void> {
    if (!chat) {
      await app.setUserSetting(key, value);
      return;
    }
    try {
      await chat.setSetting(key, value);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  const save = <K extends SummaryKey>(key: K, value: SummarySettings[K]) => store(key, toStore(key, value, !!chat));

  // After a save each control shows the value in use. It may be the one from
  // before, which redraws nothing. Anything typed meanwhile stays.
  async function saveSwitch(key: Switches, el: HTMLInputElement) {
    const sent = el.checked;
    await save(key, sent);
    if (el.checked === sent) el.checked = now[key];
  }

  async function saveCount(key: Counts, el: HTMLInputElement) {
    const sent = el.value;
    const n = Math.max(0, Math.floor(Number(sent) || 0));
    await save(key, key === 'summary_max_tokens' ? n || DEFAULT_MAX_TOKENS : n);
    if (el.value === sent) el.value = String(now[key]);
  }

  async function saveText(key: Texts, el: HTMLInputElement | HTMLTextAreaElement) {
    const sent = el.value;
    await save(key, sent.trim() ? sent : '');
    if (el.value === sent) el.value = now[key];
  }

  function clearOwn(key: string, el: HTMLElement) {
    // The button goes away with the chat's value, so the control gets the focus.
    el.closest('.setting')?.querySelector<HTMLElement>('input, textarea, button')?.focus();
    void store(key, null);
  }
</script>

{#snippet own(key: string, label: string)}
  {#if chat && key in chat.settings}
    <p class="own small">
      <span>{t('summary.own')}</span>
      <button aria-label={t('summary.useAllNamed', { setting: label })} onclick={(e) => clearOwn(key, e.currentTarget)}>{t('summary.useAll')}</button>
    </p>
  {/if}
{/snippet}

{#snippet toggle(key: Switches, label: string, hint: string)}
  <div class="setting" data-setting={key}>
    <label class="check">
      <input type="checkbox" checked={now[key]} onchange={(e) => void saveSwitch(key, e.currentTarget)} />
      <span>{label}</span>
    </label>
    <p class="muted small">{hint}</p>
    {@render own(key, label)}
  </div>
{/snippet}

{#snippet count(key: Counts, label: string, hint: string, max: number, min = 0)}
  <div class="setting" data-setting={key}>
    <label class="field">
      <span>{label}</span>
      <input type="number" {min} {max} value={now[key]} onchange={(e) => void saveCount(key, e.currentTarget)} />
    </label>
    {#if hint}<p class="muted small">{hint}</p>{/if}
    {@render own(key, label)}
  </div>
{/snippet}

<div class="settings">
  {@render toggle('summary_hide', t('summary.hide'), t('summary.hideHint'))}
  <!-- Also with hiding off: memories follow the number too. -->
  <div class="setting" data-setting="history_keep_newest">
    <label class="field">
      <span>{t('summary.keepNewest')}</span>
      <KeepNewest value={newest} label={t('summary.keepNewest')} onsave={(v) => store(NEWEST, v)} />
    </label>
    <p class="muted small">{t('summary.keepNewestHint')}</p>
    {@render own(NEWEST, t('summary.keepNewest'))}
  </div>
  {@render count('summary_keep_recent', t('summary.keepRecent'), t('summary.keepRecentHint'), 10000)}
  <div class="setting" data-setting="summary_position">
    <div class="field">
      <span aria-hidden="true">{t('summary.position')}</span>
      <Select
        value={now.summary_position}
        label={t('summary.position')}
        options={[
          { value: 'before_history', label: t('summary.beforeHistory') },
          { value: 'depth', label: t('summary.atDepth') },
        ]}
        onchange={(v) => void save('summary_position', v === 'depth' ? 'depth' : 'before_history')}
      />
    </div>
    {@render own('summary_position', t('summary.position'))}
  </div>
  {#if now.summary_position === 'depth'}{@render count('summary_depth', t('summary.depth'), '', 1000)}{/if}
  <div class="setting" data-setting="summary_template">
    <label class="field">
      <span>{t('summary.template')}</span>
      <input type="text" value={now.summary_template} onchange={(e) => void saveText('summary_template', e.currentTarget)} />
    </label>
    <p class="muted small">{t('summary.templateHint', { marker: '{{summary}}' })}</p>
    {@render own('summary_template', t('summary.template'))}
  </div>
  <div class="setting" data-setting="summary_prompt">
    <label class="field">
      <span>{t('summary.prompt')}</span>
      <textarea rows="4" value={now.summary_prompt} onchange={(e) => void saveText('summary_prompt', e.currentTarget)}></textarea>
    </label>
    <p class="muted small">{t('summary.promptHint')}</p>
    {@render own('summary_prompt', t('summary.prompt'))}
  </div>
  {@render count('summary_max_tokens', t('summary.maxTokens'), t('summary.maxTokensHint', { count: DEFAULT_MAX_TOKENS }), 100000, 1)}
  <div class="setting" data-setting="summary_connection">
    <div class="field">
      <span aria-hidden="true">{t('summary.connection')}</span>
      <Select
        value={now.summary_connection === null ? '' : String(now.summary_connection)}
        label={t('summary.connection')}
        options={[{ value: '', label: chat ? t('summary.sameConnection') : t('summary.sameConnectionAll') }, ...connections.map((c) => ({ value: String(c.id), label: c.name }))]}
        onchange={(v) => void save('summary_connection', v === '' ? null : Number(v))}
      />
    </div>
    {@render own('summary_connection', t('summary.connection'))}
  </div>
  {@render count('summary_auto_every', t('summary.autoEvery'), '', 10000)}
  {@render count('summary_auto_idle', t('summary.autoIdle'), t('summary.autoHint'), 100000)}
  {@render toggle('summary_auto_when_off', t('summary.autoWhenOff'), t('summary.autoWhenOffHint'))}
  {@render toggle('summary_auto_save', t('summary.autoSave'), t('summary.autoSaveHint'))}
</div>

<style>
  .settings { display: grid; grid-template-columns: minmax(0, 1fr); gap: 12px; }
  .setting { display: grid; grid-template-columns: minmax(0, 1fr); gap: 4px; }
  p { margin: 0; }
  .small { font-size: var(--text-sm); }
  .check { display: flex; gap: 8px; align-items: center; }
  .field { display: grid; gap: 4px; }
  .field input, textarea { width: 100%; box-sizing: border-box; }
  textarea { resize: vertical; }
  .own { display: flex; flex-wrap: wrap; gap: 4px 8px; align-items: center; }
</style>
