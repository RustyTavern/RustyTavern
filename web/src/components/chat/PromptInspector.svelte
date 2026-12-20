<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The exact request a reply would send, labeled by where each part came
     from, with the option to edit it and send that instead (PRM-05). It also
     shows the requests the chat already sent, read from the stored
     generations, and marks what changed since the one before (PRM-15). -->
<script lang="ts">
  import { closable } from '../../lib/ui/back.svelte';
  import { onMount } from 'svelte';
  import { errText } from '../../lib/app.svelte';
  import { http } from '../../lib/api/http';
  import type { GenerateKind, PreviewRequest, PromptPreview, SegmentChange, SegmentDiff, SentRequest, SentSummary } from '../../lib/api/types';
  import { tabOverrides } from '../../lib/settings/tabOverrides.svelte';
  import { BACKEND_NAMES } from '../../lib/api/backends';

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

  const KIND_LABELS: Record<GenerateKind, string> = { new: 'New reply', swipe: 'Regenerate', continue: 'Continue', impersonate: 'My reply' };
  const CHANGE_LABELS: Record<SegmentChange, string> = { same: '', added: 'Added', removed: 'Removed', changed: 'Changed' };

  let kind = $state<GenerateKind>('new');
  /** The preview of the next request, or the generation whose sent request is shown. */
  let which = $state<'next' | number>('next');
  let sentList = $state<SentSummary[]>([]);
  let sent = $state<SentRequest | null>(null);
  let onlyChanges = $state(false);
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

  /** One row per segment in send order; removed segments sit where they were. */
  const rows = $derived.by(() => {
    if (!preview) return [];
    const p = preview;
    const all: SegmentDiff[] = p.diff ?? p.segments.map((s, i) => ({ change: 'same', source: s.source, index: i }));
    return all
      .filter((d) => !onlyChanges || d.change !== 'same')
      .map((d) => ({ ...d, segment: d.index === null ? null : p.segments[d.index] }));
  });
  /** The sum of the parts, which is the estimate the server reports. */
  const partsTotal = $derived(preview ? preview.segments.reduce((n, s) => n + s.tokens, 0) : 0);
  const counts = $derived.by(() => {
    const c = { added: 0, removed: 0, changed: 0 };
    for (const d of preview?.diff ?? []) if (d.change !== 'same') c[d.change] += 1;
    return c;
  });

  async function load(exact = false) {
    loading = true;
    error = '';
    try {
      if (which === 'next') {
        const body: PreviewRequest = { kind, exact };
        const overrides = tabOverrides.forRequest(chatId);
        if (overrides) body.overrides = overrides;
        preview = await http.post<PromptPreview>(`/api/chats/${chatId}/prompt`, body);
        sent = null;
        if (!exact) edited = null;
      } else {
        sent = await http.get<SentRequest>(`/api/generations/${which}/request`);
        preview = sent.request;
        edited = null;
      }
    } catch (e) {
      error = errText(e);
      preview = null;
      sent = null;
    } finally {
      loading = false;
    }
  }
  onMount(() => {
    void load();
    // The list is extra: without it the preview still works.
    http
      .get<SentSummary[]>(`/api/chats/${chatId}/requests`)
      .then((l) => (sentList = l))
      .catch(() => (sentList = []));
  });

  function choose(value: string) {
    const next = value === 'next' ? 'next' : Number(value);
    if (next === which) return;
    if (edited !== null && !confirm('Switching throws away your edits to the prompt. Continue?')) return;
    which = next;
    if (view === 'text' && which !== 'next') view = 'parts';
    void load();
  }

  function when(seconds: number): string {
    return new Date(seconds * 1000).toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
  }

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

    {#if sentList.length}
      <select class="which" aria-label="Which request" value={String(which)} onchange={(e) => choose(e.currentTarget.value)}>
        <option value="next">Next request (preview)</option>
        {#each sentList as r (r.generation_id)}
          <option value={String(r.generation_id)}>
            Sent {when(r.sent_at)} · {KIND_LABELS[r.kind]}{r.prompt_tokens === null ? '' : ` · ${r.prompt_tokens.toLocaleString()} tokens`}
          </option>
        {/each}
      </select>
    {/if}

    {#if which === 'next'}
      <div class="kinds" role="radiogroup" aria-label="Reply type">
        {#each KINDS as k (k.kind)}
          <button role="radio" aria-checked={kind === k.kind} class={{ on: kind === k.kind }} onclick={() => pick(k.kind)}>{k.label}</button>
        {/each}
      </div>
    {:else if sent}
      <p class="muted small sentline">
        This is the request that was sent on {when(sent.sent_at)} ({KIND_LABELS[sent.kind]}), as stored with the reply. API keys are never stored or shown.
      </p>
    {/if}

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
          {#if preview.exact_tokens === null && which === 'next'}<button class="link" onclick={() => load(true)} disabled={loading}>Count exactly</button>{/if}
        </div>
      </div>

      <div class="tabs" role="tablist">
        <button role="tab" aria-selected={view === 'parts'} class={{ on: view === 'parts' }} onclick={() => (view = 'parts')}>Parts</button>
        <button role="tab" aria-selected={view === 'text'} class={{ on: view === 'text' }} onclick={() => (view = 'text')}>
          {messages ? 'Messages' : which !== 'next' ? 'Text' : `Edit${edited !== null ? ' •' : ''}`}
        </button>
        <button role="tab" aria-selected={view === 'body'} class={{ on: view === 'body' }} onclick={() => (view = 'body')}>Request</button>
      </div>

      <div class="body">
        {#if view === 'parts'}
          <div class="partsbar small">
            <span>
              {preview.segments.length} {preview.segments.length === 1 ? 'part' : 'parts'} in the order sent,
              <strong>{partsTotal.toLocaleString()} tokens</strong> in total (estimate)
            </span>
            {#if preview.diff}
              <span class="muted">
                Since the request before: {counts.added} added, {counts.removed} removed, {counts.changed} changed
              </span>
              <label class="only"><input type="checkbox" bind:checked={onlyChanges} /> Only changes</label>
            {:else}
              <span class="muted">No earlier request in this chat to compare with.</span>
            {/if}
          </div>
          {#each rows as r, i (i)}
            <details class={r.change}>
              <summary>
                {#if r.change !== 'same'}<span class="badge {r.change}">{CHANGE_LABELS[r.change]}</span>{/if}
                <span class="src">{r.source}</span>
                <span class="muted small">{(r.segment?.tokens ?? r.previous_tokens ?? 0).toLocaleString()} tokens</span>
              </summary>
              {#if r.change === 'changed'}
                <div class="muted small">Before ({(r.previous_tokens ?? 0).toLocaleString()} tokens)</div>
                <pre class="before">{r.previous}</pre>
                <div class="muted small">Now</div>
              {/if}
              {#if r.segment}<pre>{r.segment.text}</pre>{:else}<pre class="before">{r.previous}</pre>{/if}
            </details>
          {:else}
            <p class="muted small">Nothing changed since the request before.</p>
          {/each}
        {:else if view === 'text' && messages}
          <p class="muted small">{BACKEND_NAMES[preview.backend] ?? preview.backend} takes the prompt as {messages.length} messages. Editing is for text-completion services.</p>
          {#each messages as m, i (i)}
            <div class="msg {m.role}">
              <div class="role small">{ROLES[m.role] ?? m.role}</div>
              <pre>{m.content}</pre>
            </div>
          {/each}
        {:else if view === 'text' && which !== 'next'}
          <pre>{preview.prompt}</pre>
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
      {#if which === 'next'}
        <button class="primary" disabled={!preview || loading} onclick={() => onsend(kind, edited ?? undefined)}>
          {edited !== null ? 'Send edited prompt' : 'Send'}
        </button>
      {/if}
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
  .which { width: 100%; min-width: 0; }
  .sentline { margin: 0; }
  .partsbar { display: flex; flex-wrap: wrap; gap: 4px 12px; align-items: baseline; padding: 2px 0 4px; }
  .only { display: inline-flex; gap: 4px; align-items: center; white-space: nowrap; }
  details { background: var(--bg-2); border-radius: 6px; padding: 4px 8px; border-left: 3px solid transparent; }
  details.added { border-left-color: var(--ok, #5a5); }
  details.removed { border-left-color: var(--danger, #d66); }
  details.changed { border-left-color: var(--accent); }
  summary { display: flex; flex-wrap: wrap; gap: 4px 8px; align-items: baseline; cursor: pointer; }
  .src { font-weight: 600; min-width: 0; overflow-wrap: anywhere; }
  /* The word carries the meaning; the color only helps scanning. */
  .badge { font-size: 11px; font-weight: 600; border-radius: 4px; padding: 0 6px; border: 1px solid currentColor; }
  .badge.added { color: var(--ok, #5a5); }
  .badge.removed { color: var(--danger, #d66); }
  .badge.changed { color: var(--accent); }
  details.removed .src { text-decoration: line-through; }
  pre.before { opacity: 0.7; border-left: 2px solid var(--border); padding-left: 6px; }
  pre { white-space: pre-wrap; word-break: break-word; font-size: 12px; margin: 6px 0; }
  textarea { flex: 1; min-height: 240px; width: 100%; resize: none; font-family: ui-monospace, monospace; font-size: 12px; }
</style>
