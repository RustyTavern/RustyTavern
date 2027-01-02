<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The exact request a reply would send, labeled by where each part came
     from, with the option to edit it and send that instead (PRM-05). It also
     shows the requests the chat already sent, read from the stored
     generations, and marks what changed since the one before (PRM-15). -->
<script lang="ts">
  import { tabKeys } from '../../lib/ui/arrowKeys';
  import Select from '../ui/Select.svelte';
  import ExpandBox from '../ui/ExpandBox.svelte';
  import { askConfirm } from '../../lib/ui/dialog.svelte';
  import { modal } from '../../lib/ui/modal.svelte';
  import { onMount } from 'svelte';
  import { errText } from '../../lib/app.svelte';
  import { http } from '../../lib/api/http';
  import type { GenerateKind, PreviewRequest, PromptHeard, PromptPreview, SegmentChange, SegmentDiff, SentRequest, SentSummary } from '../../lib/api/types';
  import type { EditedPrompt, ReplyKind } from '../../lib/chat/generation.svelte';
  import { tabOverrides } from '../../lib/settings/tabOverrides.svelte';
  import { BACKEND_NAMES } from '../../lib/api/backends';
  import { fmt, t } from '../../lib/i18n/index.svelte';
  import LoreList from './LoreList.svelte';

  interface Props {
    chatId: number;
    /** What the next reply was asked to do; '' for nothing. */
    instruction: string;
    onclose: () => void;
    onsend: (kind: ReplyKind, prompt: EditedPrompt | undefined) => void;
  }

  let { chatId, instruction, onclose, onsend }: Props = $props();

  const KINDS = [
    { kind: 'new', label: 'chat.prompt.kinds.new' },
    { kind: 'swipe', label: 'chat.prompt.kinds.swipe' },
    { kind: 'continue', label: 'chat.prompt.kinds.continue' },
    { kind: 'impersonate', label: 'chat.prompt.kinds.impersonate' },
  ] as const satisfies readonly { kind: ReplyKind; label: string }[];

  const KIND_LABELS = Object.fromEntries(KINDS.map((k) => [k.kind, k.label])) as Record<GenerateKind, (typeof KINDS)[number]['label']>;
  const CHANGE_LABELS = {
    added: 'chat.prompt.change.added',
    removed: 'chat.prompt.change.removed',
    changed: 'chat.prompt.change.changed',
  } as const satisfies Record<Exclude<SegmentChange, 'same'>, string>;

  let kind = $state<ReplyKind>('new');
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
  /** Who heard what the edited text was made from. Counting the tokens loads
      a new preview and keeps the edits, so this is the one they began with. */
  let editedFrom: PromptHeard | undefined;

  const ROLES = { system: 'chat.prompt.role.system', user: 'chat.prompt.role.user', character: 'chat.prompt.role.character' } as const;
  /** Chat services get messages; editing them as one text would flatten the roles. */
  const messages = $derived(preview?.messages ?? null);
  const used = $derived(preview ? (preview.exact_tokens ?? preview.tokens) : 0);
  const budget = $derived(preview ? Math.max(1, preview.context_length - preview.max_tokens) : 1);
  /** Why this prompt would not be sent. An edited one is sent as it is, but
      what it was built without stays missing, so that is still said. */
  const refused = $derived(edited === null ? preview?.does_not_fit : undefined);
  const notice = $derived(refused ?? (preview?.does_not_fit ? t('chat.prompt.editedFromTooLong') : undefined));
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
        if (instruction) body.instruction = instruction;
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

  function edit(text: string) {
    if (edited === null) editedFrom = preview?.heard;
    edited = text === preview?.prompt ? null : text;
  }

  async function choose(value: string) {
    const next = value === 'next' ? 'next' : Number(value);
    if (next === which) return;
    if (edited !== null && !await askConfirm(t('chat.prompt.switchConfirm'))) return;
    which = next;
    if (view === 'text' && which !== 'next') view = 'parts';
    void load();
  }

  function when(seconds: number): string {
    return fmt.dateTime(seconds * 1000, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
  }

  async function pick(k: ReplyKind) {
    if (k === kind) return;
    if (edited !== null && !await askConfirm(t('chat.prompt.switchConfirm'))) return;
    kind = k;
    void load();
  }
</script>

<div class="modal" {@attach modal(onclose)} role="dialog" aria-modal="true" aria-labelledby="pi-title">
  <div class="dialog">
    <header>
      <h2 id="pi-title">{t('chat.prompt.title')}</h2>
      <button class="icon" aria-label={t('common.action.close')} onclick={onclose}>✕</button>
    </header>

    {#if sentList.length}
      <Select
        class="which"
        label={t('chat.prompt.which')}
        value={String(which)}
        options={[
          { value: 'next', label: t('chat.prompt.next') },
          ...sentList.map((r) => ({
            value: String(r.generation_id),
            label:
              r.prompt_tokens === null
                ? t('chat.prompt.sentOption', { when: when(r.sent_at), kind: t(KIND_LABELS[r.kind]) })
                : t('chat.prompt.sentOptionTokens', { when: when(r.sent_at), kind: t(KIND_LABELS[r.kind]), count: r.prompt_tokens })
          }))
        ]}
        onchange={choose}
      />
    {/if}

    {#if which === 'next'}
      <div class="kinds" role="radiogroup" aria-label={t('chat.prompt.kind')}>
        {#each KINDS as k (k.kind)}
          <button role="radio" aria-checked={kind === k.kind} class={{ on: kind === k.kind }} onclick={() => pick(k.kind)}>{t(k.label)}</button>
        {/each}
      </div>
    {:else if sent}
      <p class="muted small sentline">{t('chat.prompt.sentNote', { when: when(sent.sent_at), kind: t(KIND_LABELS[sent.kind]) })}</p>
    {/if}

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
          {#if preview.dropped && !preview.does_not_fit}{t('chat.prompt.dropped', { count: preview.dropped })}{/if}
          {#if preview.exact_tokens === null && which === 'next'}<button class="link" onclick={() => load(true)} disabled={loading}>{t('chat.prompt.countExactly')}</button>{/if}
        </div>
      </div>
      {#if notice}
        <p class="error refused" role="alert">{notice}</p>
      {/if}
      {#if preview.left_out && (preview.left_out.messages || preview.left_out.unheard || preview.left_out.summary)}
        <p class="muted small left-out">
          {#if preview.left_out.messages}{t('chat.prompt.leftOut', { name: preview.left_out.name, count: preview.left_out.messages })}{/if}
          {#if preview.left_out.unheard}{t('chat.prompt.unheard', { name: preview.left_out.name, count: preview.left_out.unheard })}{/if}
          {#if preview.left_out.summary}{t('chat.prompt.summaryLeftOut', { name: preview.left_out.name })}{/if}
        </p>
      {/if}
      {#if edited === null && preview.recalled?.length}
        <div class="muted small recalled">
          {t('chat.prompt.recalled', { count: preview.recalled.length })}
          <ul>
            {#each preview.recalled as r (r.message_id)}
              <li>{t('chat.prompt.recalledFor', { number: r.number, name: r.name, words: r.words.join(', ') })}</li>
            {/each}
          </ul>
        </div>
      {/if}
      {#if edited === null && preview.first_calls?.length}
        <p class="muted small left-out">{t('chat.prompt.firstCalls', { calls: preview.first_calls.map((c) => `${c.label} (${c.tool})`).join(', ') })}</p>
      {/if}

      <div class="tabs" role="tablist" {@attach tabKeys()}>
        <button role="tab" aria-selected={view === 'parts'} tabindex={view === 'parts' ? 0 : -1} class={{ on: view === 'parts' }} onclick={() => (view = 'parts')}>{t('chat.prompt.parts')}</button>
        <button role="tab" aria-selected={view === 'text'} tabindex={view === 'text' ? 0 : -1} class={{ on: view === 'text' }} onclick={() => (view = 'text')}>
          {messages ? t('chat.prompt.messages') : which !== 'next' ? t('chat.prompt.textTab') : edited !== null ? t('chat.prompt.editChanged') : t('chat.prompt.edit')}
        </button>
        <button role="tab" aria-selected={view === 'body'} tabindex={view === 'body' ? 0 : -1} class={{ on: view === 'body' }} onclick={() => (view = 'body')}>{t('chat.prompt.request')}</button>
      </div>

      <div class="body">
        {#if view === 'parts'}
          <details class="lore">
            <summary><span class="src">{t('chat.prompt.loreEntries')}</span><span class="muted small">{t(edited !== null ? 'chat.prompt.loreUsedBefore' : 'chat.prompt.loreUsed', { count: preview.lore.length })}</span></summary>
            <div class="lore-list"><LoreList entries={preview.lore} onopen={onclose} /></div>
          </details>
          <div class="partsbar small">
            <span>
              {t('chat.prompt.partsCount', { count: preview.segments.length })}
              <strong>{t('chat.prompt.partsTotal', { count: partsTotal })}</strong>
            </span>
            {#if preview.diff}
              <span class="muted">{t('chat.prompt.diffSummary', counts)}</span>
              <label class="only"><input type="checkbox" bind:checked={onlyChanges} /> {t('chat.prompt.onlyChanges')}</label>
            {:else}
              <span class="muted">{t('chat.prompt.noEarlier')}</span>
            {/if}
          </div>
          {#each rows as r, i (i)}
            <details class={r.change}>
              <summary>
                {#if r.change !== 'same'}<span class="badge {r.change}">{t(CHANGE_LABELS[r.change])}</span>{/if}
                <span class="src">{r.source}</span>
                <span class="muted small">{t('chat.prompt.segmentTokens', { count: r.segment?.tokens ?? r.previous_tokens ?? 0 })}</span>
              </summary>
              {#if r.change === 'changed'}
                <div class="muted small">{t('chat.prompt.before', { count: r.previous_tokens ?? 0 })}</div>
                <pre class="before">{r.previous}</pre>
                <div class="muted small">{t('chat.prompt.now')}</div>
              {/if}
              {#if r.segment}<pre>{r.segment.text}</pre>{:else}<pre class="before">{r.previous}</pre>{/if}
            </details>
          {:else}
            <p class="muted small">{t('chat.prompt.noChanges')}</p>
          {/each}
        {:else if view === 'text' && messages}
          <p class="muted small">{t('chat.prompt.asMessages', { backend: BACKEND_NAMES[preview.backend] ?? preview.backend, count: messages.length })}</p>
          {#each messages as m, i (i)}
            <div class="msg {m.role}">
              <div class="role small">{m.role in ROLES ? t(ROLES[m.role as keyof typeof ROLES]) : m.role}</div>
              <pre>{m.content}</pre>
            </div>
          {/each}
        {:else if view === 'text' && which !== 'next'}
          <pre>{preview.prompt}</pre>
        {:else if view === 'text'}
          <ExpandBox label={t('chat.prompt.text')}><textarea
            aria-label={t('chat.prompt.text')}
            value={edited ?? preview.prompt}
            oninput={(e) => edit(e.currentTarget.value)}
          ></textarea></ExpandBox>
          {#if edited !== null}<button class="link" onclick={() => (edited = null)}>{t('chat.prompt.undoEdits')}</button>{/if}
        {:else}
          <pre>{JSON.stringify(preview.body, null, 2)}</pre>
        {/if}
      </div>
    {/if}

    <footer>
      <span class="muted small">{edited !== null ? t('chat.prompt.editedOnce') : ''}</span>
      <button onclick={onclose}>{t('common.action.close')}</button>
      {#if which === 'next'}
        <button class="primary" disabled={!preview || loading || !!refused} onclick={() => onsend(kind, edited === null ? undefined : { text: edited, heard: editedFrom })}>
          {edited !== null ? t('chat.prompt.sendEdited') : t('chat.prompt.send')}
        </button>
      {/if}
    </footer>
  </div>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(860px, 100%); height: min(90%, 900px); display: flex; flex-direction: column; gap: 10px; min-height: 0; }
  header, footer { display: flex; align-items: center; gap: 8px; }
  header h2 { margin: 0; font-size: var(--text-2xl); flex: 1; }
  footer span { flex: 1; }
  .kinds, .tabs { display: flex; gap: 6px; flex-wrap: wrap; }
  .kinds button.on, .tabs button.on { background: var(--accent); color: var(--bg); }
  .meter { display: grid; gap: 4px; }
  .bar { height: 6px; border-radius: var(--radius-xs); background: var(--bg-2); overflow: hidden; }
  .fill { height: 100%; background: var(--accent); }
  .fill.over { background: var(--danger); }
  .small { font-size: var(--text-sm); }
  .link { background: none; border: none; color: var(--accent); padding: 0 4px; cursor: pointer; font-size: var(--text-sm); }
  .body { flex: 1; min-height: 0; overflow-y: auto; display: flex; flex-direction: column; gap: 4px; }
  .msg { background: var(--bg-2); border-radius: var(--radius-sm); padding: 4px 8px; border-left: 3px solid var(--border); }
  .msg.system { border-left-color: var(--muted); }
  .msg.user { border-left-color: var(--accent); }
  .msg .role { font-weight: 600; }
  :global(.select.which) { width: 100%; min-width: 0; }
  .sentline, .refused { margin: 0; }
  .recalled ul { margin: 2px 0 0; padding-left: 18px; max-height: 20vh; overflow-y: auto; overflow-wrap: anywhere; }
  .partsbar { display: flex; flex-wrap: wrap; gap: 4px 12px; align-items: baseline; padding: 2px 0 4px; }
  .only { display: inline-flex; gap: 4px; align-items: center; white-space: nowrap; }
  details { background: var(--bg-2); border-radius: var(--radius-sm); padding: 4px 8px; border-left: 3px solid transparent; }
  details.added { border-left-color: var(--ok); }
  details.removed { border-left-color: var(--danger); }
  details.changed { border-left-color: var(--accent); }
  summary { display: flex; flex-wrap: wrap; gap: 4px 8px; align-items: baseline; cursor: pointer; }
  .src { font-weight: 600; min-width: 0; overflow-wrap: anywhere; }
  /* The word carries the meaning; the color only helps scanning. */
  .badge { font-size: var(--text-xs); font-weight: 600; border-radius: var(--radius-xs); padding: 0 6px; border: 1px solid currentColor; }
  .badge.added { color: var(--ok); }
  .badge.removed { color: var(--danger); }
  .badge.changed { color: var(--accent); }
  details.removed .src { text-decoration: line-through; }
  pre.before { opacity: 0.7; border-left: 2px solid var(--border); padding-left: 6px; }
  .lore-list { margin: 6px 0; }
  pre { white-space: pre-wrap; word-break: break-word; font-size: var(--text-sm); margin: 6px 0; }
  textarea { flex: 1; min-height: 240px; width: 100%; resize: none; font-family: var(--mono); font-size: var(--code-box-size); }
</style>
