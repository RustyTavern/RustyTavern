<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- "Try it in this tab" (SYS-17 tab scope): sampler values that only this
     browser tab sends with its replies. Nothing is saved unless the user
     keeps them for the chat, so tweaks in one tab never change another. -->
<script lang="ts">
  import { modal } from '../../lib/ui/modal.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { tabOverrides } from '../../lib/settings/tabOverrides.svelte';
  import { http, qs } from '../../lib/api/http';
  import type { SettingsInUse } from '../../lib/api/types';
  import { BUILT_IN } from '../../lib/settings/generationFields';

  let { chat, onclose }: { chat: ChatState; onclose: () => void } = $props();

  // `max_tokens` is a plain reply setting, not a sampler, so it has no prefix.
  const FIELDS = [
    { key: 'max_tokens', label: 'chat.tweaks.field.maxTokens', step: 1 },
    { key: 'temperature', label: 'chat.tweaks.field.temperature', step: 0.01 },
    { key: 'min_p', label: 'chat.tweaks.field.minP', step: 0.01 },
    { key: 'top_p', label: 'chat.tweaks.field.topP', step: 0.01 },
    { key: 'top_k', label: 'chat.tweaks.field.topK', step: 1 },
    { key: 'rep_pen', label: 'chat.tweaks.field.repPen', step: 0.01 },
    { key: 'dry_multiplier', label: 'chat.tweaks.field.dry', step: 0.01 },
    { key: 'xtc_probability', label: 'chat.tweaks.field.xtc', step: 0.01 },
    { key: 'seed', label: 'chat.tweaks.field.seed', step: 1 },
  ] as const;

  const slot = (key: string) => (key === 'max_tokens' ? key : `sampler.${key}`);

  const mine = $derived(tabOverrides.get(chat.id));
  const count = $derived(Object.keys(mine).length);

  // What the chat's reply uses below its own settings (the connection, the
  // preset, the character and your defaults), worked out by the server with
  // the rules a reply follows.
  let inUse = $state.raw<SettingsInUse | null>(null);
  $effect(() => {
    const id = chat.id;
    http
      .get<SettingsInUse>('/api/settings/in-use' + qs({ scope: `chat:${id}` }))
      .then((v) => id === chat.id && (inUse = v))
      .catch(() => {});
  });

  /** What a reply uses without the tab value. Where nothing sets a number the backend decides, so no number is shown. */
  function inherited(key: string): string {
    const k = slot(key);
    // `samplers` is the older one-object form, still honored by the server.
    const old = (s: Record<string, { value: unknown }>) => (s.samplers?.value as Record<string, unknown> | undefined)?.[key];
    const v = chat.settings[k]?.value ?? old(chat.settings) ?? inUse?.values[k]?.wider?.value;
    if (typeof v === 'number') return String(v);
    if (key === 'max_tokens' && inUse) return String(BUILT_IN.maxTokens);
    return t('chat.tweaks.inherited');
  }

  function set(key: string, raw: string) {
    const v = raw.trim() === '' ? undefined : Number(raw);
    if (v !== undefined && !Number.isFinite(v)) return;
    // The server reads a whole number of at least 1 for reply length.
    tabOverrides.set(chat.id, slot(key), key === 'max_tokens' && v !== undefined ? Math.max(1, Math.round(v)) : v);
  }

  let saving = $state(false);
  async function keep() {
    saving = true;
    try {
      for (const [k, v] of Object.entries(mine)) await chat.setSetting(k, v);
      tabOverrides.clear(chat.id);
      app.toast(t('chat.tweaks.kept'));
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      saving = false;
    }
  }
</script>


<div class="modal" {@attach modal(onclose)} role="dialog" aria-modal="true" aria-labelledby="tt-title">
  <div class="dialog">
    <header>
      <h2 id="tt-title">{t('chat.tweaks.title')}</h2>
      <button class="icon" onclick={onclose} aria-label={t('common.action.close')}>✕</button>
    </header>
    <p class="muted small">{t('chat.tweaks.intro')}</p>
    <div class="grid">
      {#each FIELDS as f (f.key)}
        <label>
          <span>{t(f.label)}</span>
          <input
            type="number"
            step={f.step}
            value={typeof mine[slot(f.key)] === 'number' ? String(mine[slot(f.key)]) : ''}
            placeholder={inherited(f.key)}
            onchange={(e) => set(f.key, e.currentTarget.value)}
          />
        </label>
      {/each}
    </div>
    <div class="row">
      <button disabled={!count} onclick={() => tabOverrides.clear(chat.id)}>{t('chat.tweaks.clear')}</button>
      <span class="grow"></span>
      <button disabled={!count || saving} onclick={keep} title={t('chat.tweaks.keepHint')}>{t('chat.tweaks.keep')}</button>
    </div>
  </div>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(480px, 100%); max-height: 90%; overflow-y: auto; display: grid; gap: 10px; }
  header { display: flex; align-items: center; }
  h2 { margin: 0; font-size: var(--text-xl); flex: 1; }
  .small { font-size: var(--text-sm); margin: 0; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(180px, 1fr)); gap: 8px; }
  label { display: grid; gap: 2px; font-size: var(--text-md); }
  .row { display: flex; gap: 8px; }
  .grow { flex: 1; }
</style>
