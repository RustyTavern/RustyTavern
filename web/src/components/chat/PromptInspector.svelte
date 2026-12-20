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
  import LoreList from './LoreList.svelte';

  interface Props {
    chatId: number;
    onclose: () => void;
    onsend: (kind: GenerateKind, prompt: string | undefined) => void;
  }
  let { chatId, onclose, onsend }: Props = $props();

  const KINDS: { kind: GenerateKind; label: string }[] = [
    { kind: 'new', label: 'New reply' },
    { kind: 'swipe', label: 'Regenerate' },
    { kind: 'continue', label: 'Continue' },
    { kind: 'impersonate', label: 'My reply' },
  ];

  let kind = $state<GenerateKind>('new');
  let preview = $state<PromptPreview | null>(null);
  let loading = $state(false);
  let error = $state('');
  let view = $state<'parts' | 'text' | 'body'>('parts');
  /** The prompt as edited; null while it matches the built one. */
  let edited = $state<string | null>(null);

  const ROLES = { system: 'System', user: 'You', character: 'Character' } as const;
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
    if (edited !== null && !confirm('Switching throws away your edits to the prompt. Continue?')) return;
    kind = k;
    void load();
  }
</script>

<div class="modal" {@attach closable(onclose)} role="dialog" aria-modal="true" aria-labelledby="pi-title">
  <div class="dialog">
    <header>
      <h2 id="pi-title">Prompt</h2>
      <button class="icon" aria-label="Close" onclick={onclose}>✕</button>
    </header>

    <div class="kinds" role="radiogroup" aria-label="Reply type">
      {#each KINDS as k (k.kind)}
        <button role="radio" aria-checked={kind === k.kind} class={{ on: kind === k.kind }} onclick={() => pick(k.kind)}>{k.label}</button>
      {/each}
    </div>

    {#if error}
      <p class="error" role="alert">{error}</p>
    {:else if !preview}
      <p class="muted">{loading ? 'Building the prompt…' : ''}</p>
    {:else}
      <div class="meter" title="Prompt tokens against the room left after the reply">
        <div class="bar"><div class={{ fill: true, over: pct >= 100 }} style:width="{pct}%"></div></div>
        <div class="muted small">
          {used.toLocaleString()} {preview.exact_tokens === null ? 'tokens (estimate)' : 'tokens'} of {budget.toLocaleString()}
          ({preview.context_length.toLocaleString()} context, {preview.max_tokens.toLocaleString()} for the reply)
          {#if preview.dropped}· {preview.dropped} older {preview.dropped === 1 ? 'message' : 'messages'} left out to fit{/if}
          {#if preview.exact_tokens === null}<button class="link" onclick={() => load(true)} disabled={loading}>Count exactly</button>{/if}
        </div>
      </div>

      <div class="tabs" role="tablist">
        <button role="tab" aria-selected={view === 'parts'} class={{ on: view === 'parts' }} onclick={() => (view = 'parts')}>Parts</button>
        <button role="tab" aria-selected={view === 'text'} class={{ on: view === 'text' }} onclick={() => (view = 'text')}>
          {messages ? 'Messages' : `Edit${edited !== null ? ' •' : ''}`}
        </button>
        <button role="tab" aria-selected={view === 'body'} class={{ on: view === 'body' }} onclick={() => (view = 'body')}>Request</button>
      </div>

      <div class="body">
        {#if view === 'parts'}
          <details class="lore">
            <summary><span class="src">Lore entries</span><span class="muted small">{preview.lore.length} used{edited !== null ? ' before your edits' : ''}</span></summary>
            <div class="lore-list"><LoreList entries={preview.lore} onopen={onclose} /></div>
          </details>
          {#each preview.segments as s, i (i)}
            <details>
              <summary><span class="src">{s.source}</span><span class="muted small">{s.tokens.toLocaleString()} tokens</span></summary>
              <pre>{s.text}</pre>
            </details>
          {/each}
        {:else if view === 'text' && messages}
          <p class="muted small">{BACKEND_NAMES[preview.backend] ?? preview.backend} takes the prompt as {messages.length} messages. Editing is for text-completion services.</p>
          {#each messages as m, i (i)}
            <div class="msg {m.role}">
              <div class="role small">{ROLES[m.role] ?? m.role}</div>
              <pre>{m.content}</pre>
            </div>
          {/each}
        {:else if view === 'text'}
          <textarea
            aria-label="Prompt text"
            value={edited ?? preview.prompt}
            oninput={(e) => (edited = e.currentTarget.value === preview?.prompt ? null : e.currentTarget.value)}
          ></textarea>
          {#if edited !== null}<button class="link" onclick={() => (edited = null)}>Undo my edits</button>{/if}
        {:else}
          <pre>{JSON.stringify(preview.body, null, 2)}</pre>
        {/if}
      </div>
    {/if}

    <footer>
      <span class="muted small">{edited !== null ? 'Your edited prompt is sent once; settings are not changed.' : ''}</span>
      <button onclick={onclose}>Close</button>
      <button class="primary" disabled={!preview || loading} onclick={() => onsend(kind, edited ?? undefined)}>
        {edited !== null ? 'Send edited prompt' : 'Send'}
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
