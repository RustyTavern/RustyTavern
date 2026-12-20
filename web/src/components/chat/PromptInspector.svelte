<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The exact request a reply would send, labeled by where each part came
     from, with the option to edit it and send that instead (PRM-05). -->
<script lang="ts">
  import { closable } from '../../lib/ui/back.svelte';
  import { onMount } from 'svelte';
  import { errText } from '../../lib/app.svelte';
  import { http } from '../../lib/api/http';
  import type { GenerateKind, PreviewRequest, PromptPreview } from '../../lib/api/types';
  import { tabOverrides } from '../../lib/settings/tabOverrides.svelte';
  import { BACKEND_NAMES } from '../../lib/api/backends';
  import { fmt, t } from '../../lib/i18n/index.svelte';
  import LoreList from './LoreList.svelte';

  interface Props {
    chatId: number;
    onclose: () => void;
    onsend: (kind: GenerateKind, prompt: string | undefined) => void;
  }
  let { chatId, onclose, onsend }: Props = $props();

  const KINDS = [
    { kind: 'new', label: 'chat.prompt.kinds.new' },
    { kind: 'swipe', label: 'chat.prompt.kinds.swipe' },
    { kind: 'continue', label: 'chat.prompt.kinds.continue' },
    { kind: 'impersonate', label: 'chat.prompt.kinds.impersonate' },
  ] as const satisfies readonly { kind: GenerateKind; label: string }[];

  let kind = $state<GenerateKind>('new');
  let preview = $state<PromptPreview | null>(null);
  let loading = $state(false);
  let error = $state('');
  let view = $state<'parts' | 'text' | 'body'>('parts');
  /** The prompt as edited; null while it matches the built one. */
  let edited = $state<string | null>(null);

  const ROLES = { system: 'chat.prompt.role.system', user: 'chat.prompt.role.user', character: 'chat.prompt.role.character' } as const;
  /** Chat services get messages; editing them as one text would flatten the roles. */
  const messages = $derived(preview?.messages ?? null);
  const used = $derived(preview ? (preview.exact_tokens ?? preview.tokens) : 0);
  const budget = $derived(preview ? Math.max(1, preview.context_length - preview.max_tokens) : 1);
  const pct = $derived(Math.min(100, Math.round((used / budget) * 100)));

  async function load(exact = false) {
    loading = true;
    error = '';
    const body: PreviewRequest = { kind, exact };
    const overrides = tabOverrides.forRequest(chatId);
    if (overrides) body.overrides = overrides;
    try {
      preview = await http.post<PromptPreview>(`/api/chats/${chatId}/prompt`, body);
      if (!exact) edited = null;
    } catch (e) {
      error = errText(e);
      preview = null;
    } finally {
      loading = false;
    }
  }
  onMount(() => void load());

  function pick(k: GenerateKind) {
    if (k === kind) return;
    if (edited !== null && !confirm(t('chat.prompt.switchConfirm'))) return;
    kind = k;
    void load();
  }
</script>

<div class="modal" {@attach closable(onclose)} role="dialog" aria-modal="true" aria-labelledby="pi-title">
  <div class="dialog">
    <header>
      <h2 id="pi-title">{t('chat.prompt.title')}</h2>
      <button class="icon" aria-label={t('common.action.close')} onclick={onclose}>✕</button>
    </header>

    <div class="kinds" role="radiogroup" aria-label={t('chat.prompt.kind')}>
      {#each KINDS as k (k.kind)}
        <button role="radio" aria-checked={kind === k.kind} class={{ on: kind === k.kind }} onclick={() => pick(k.kind)}>{t(k.label)}</button>
      {/each}
    </div>

    {#if error}
      <p class="error" role="alert">{error}</p>
    {:else if !preview}
      <p class="muted">{loading ? t('chat.prompt.building') : ''}</p>
    {:else}
      <div class="meter" title={t('chat.prompt.meterHint')}>
        <div class="bar"><div class={{ fill: true, over: pct >= 100 }} style:width="{pct}%"></div></div>
        <div class="muted small">
          {t(preview.exact_tokens === null ? 'chat.prompt.tokensEstimate' : 'chat.prompt.tokens', { used, budget })}
          {t('chat.prompt.room', { context: preview.context_length, reply: preview.max_tokens })}
          {#if preview.dropped}{t('chat.prompt.dropped', { count: preview.dropped })}{/if}
          {#if preview.exact_tokens === null}<button class="link" onclick={() => load(true)} disabled={loading}>{t('chat.prompt.countExactly')}</button>{/if}
        </div>
      </div>

      <div class="tabs" role="tablist">
        <button role="tab" aria-selected={view === 'parts'} class={{ on: view === 'parts' }} onclick={() => (view = 'parts')}>{t('chat.prompt.parts')}</button>
        <button role="tab" aria-selected={view === 'text'} class={{ on: view === 'text' }} onclick={() => (view = 'text')}>
          {messages ? t('chat.prompt.messages') : edited !== null ? t('chat.prompt.editChanged') : t('chat.prompt.edit')}
        </button>
        <button role="tab" aria-selected={view === 'body'} class={{ on: view === 'body' }} onclick={() => (view = 'body')}>{t('chat.prompt.request')}</button>
      </div>

      <div class="body">
        {#if view === 'parts'}
          <details class="lore">
            <summary><span class="src">{t('chat.prompt.loreEntries')}</span><span class="muted small">{t(edited !== null ? 'chat.prompt.loreUsedBefore' : 'chat.prompt.loreUsed', { count: preview.lore.length })}</span></summary>
            <div class="lore-list"><LoreList entries={preview.lore} onopen={onclose} /></div>
          </details>
          {#each preview.segments as s, i (i)}
            <details>
              <summary><span class="src">{s.source}</span><span class="muted small">{t('chat.prompt.segmentTokens', { count: s.tokens })}</span></summary>
              <pre>{s.text}</pre>
            </details>
          {/each}
        {:else if view === 'text' && messages}
          <p class="muted small">{t('chat.prompt.asMessages', { backend: BACKEND_NAMES[preview.backend] ?? preview.backend, count: messages.length })}</p>
          {#each messages as m, i (i)}
            <div class="msg {m.role}">
              <div class="role small">{m.role in ROLES ? t(ROLES[m.role as keyof typeof ROLES]) : m.role}</div>
              <pre>{m.content}</pre>
            </div>
          {/each}
        {:else if view === 'text'}
          <textarea
            aria-label={t('chat.prompt.text')}
            value={edited ?? preview.prompt}
            oninput={(e) => (edited = e.currentTarget.value === preview?.prompt ? null : e.currentTarget.value)}
          ></textarea>
          {#if edited !== null}<button class="link" onclick={() => (edited = null)}>{t('chat.prompt.undoEdits')}</button>{/if}
        {:else}
          <pre>{JSON.stringify(preview.body, null, 2)}</pre>
        {/if}
      </div>
    {/if}

    <footer>
      <span class="muted small">{edited !== null ? t('chat.prompt.editedOnce') : ''}</span>
      <button onclick={onclose}>{t('common.action.close')}</button>
      <button class="primary" disabled={!preview || loading} onclick={() => onsend(kind, edited ?? undefined)}>
        {edited !== null ? t('chat.prompt.sendEdited') : t('chat.prompt.send')}
      </button>
    </footer>
  </div>
</div>

<style>
  .modal { position: fixed; inset: 0; background: rgb(0 0 0 / 0.6); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(860px, 100%); height: min(90%, 900px); display: flex; flex-direction: column; gap: 10px; min-height: 0; }
  header, footer { display: flex; align-items: center; gap: 8px; }
  header h2 { margin: 0; font-size: 18px; flex: 1; }
  footer span { flex: 1; }
  .kinds, .tabs { display: flex; gap: 6px; flex-wrap: wrap; }
  .kinds button.on, .tabs button.on { background: var(--accent); color: var(--bg); }
  .meter { display: grid; gap: 4px; }
  .bar { height: 6px; border-radius: 3px; background: var(--bg-2); overflow: hidden; }
  .fill { height: 100%; background: var(--accent); }
  .fill.over { background: var(--danger, #d66); }
  .small { font-size: 12px; }
  .link { background: none; border: none; color: var(--accent); padding: 0 4px; cursor: pointer; font-size: 12px; }
  .body { flex: 1; min-height: 0; overflow-y: auto; display: flex; flex-direction: column; gap: 4px; }
  .msg { background: var(--bg-2); border-radius: 6px; padding: 4px 8px; border-left: 3px solid var(--border); }
  .msg.system { border-left-color: var(--muted, var(--border)); }
  .msg.user { border-left-color: var(--accent); }
  .msg .role { font-weight: 600; }
  details { background: var(--bg-2); border-radius: 6px; padding: 4px 8px; }
  summary { display: flex; gap: 8px; align-items: baseline; cursor: pointer; }
  .src { font-weight: 600; }
  .lore-list { margin: 6px 0; }
  pre { white-space: pre-wrap; word-break: break-word; font-size: 12px; margin: 6px 0; }
  textarea { flex: 1; min-height: 240px; width: 100%; resize: none; font-family: ui-monospace, monospace; font-size: 12px; }
</style>
