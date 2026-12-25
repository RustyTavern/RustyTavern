<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The chat's summary (SUM-03): read and edit it, have the model update it
     as a draft you accept or discard, restore earlier versions, and set how
     it goes into requests. All state is on the server, so closing this or
     the tab loses nothing. -->
<script lang="ts">
  import { untrack } from 'svelte';
  import Select from '../ui/Select.svelte';
  import { modal } from '../../lib/ui/modal.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http } from '../../lib/api/http';
  import type { Connection, StoredSummary } from '../../lib/api/types';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { keepNewest } from '../../lib/chat/summary.svelte';
  import { fmt, t } from '../../lib/i18n/index.svelte';

  let { chat }: { chat: ChatState } = $props();
  const sum = $derived(chat.summary);

  let text = $state('');
  let shownRev = $state(-1);
  /** What the text box was last filled from, to tell typing from a stale box. */
  let shownContent = '';
  let draftText = $state('');
  let draftFor = $state(0);
  let connections = $state<Connection[]>([]);
  let busy = $state(false);

  const stored = $derived(sum.summary);
  const job = $derived(sum.job);
  const working = $derived(job !== null && (job.status === 'queued' || job.status === 'running'));
  const reviewing = $derived(job !== null && !working && job.draft === 'open');
  const dirty = $derived(text !== (stored?.content ?? ''));
  const reach = $derived(sum.reach);
  const hide = $derived(chat.settings.summary_hide?.value !== false);
  const position = $derived(chat.settings.summary_position?.value === 'depth' ? 'depth' : 'before_history');
  const depth = $derived(typeof chat.settings.summary_depth?.value === 'number' ? (chat.settings.summary_depth.value as number) : 4);
  const template = $derived(typeof chat.settings.summary_template?.value === 'string' ? (chat.settings.summary_template.value as string) : '');
  const prompt = $derived(typeof chat.settings.summary_prompt?.value === 'string' ? (chat.settings.summary_prompt.value as string) : '');
  const count = (key: string) => {
    const v = chat.settings[key]?.value;
    return typeof v === 'number' && v > 0 ? v : 0;
  };
  /** What the server uses when none is set (rt-engine summary::DEFAULT_MAX_TOKENS). */
  const DEFAULT_MAX_TOKENS = 600;
  const maxTokens = $derived(count('summary_max_tokens'));
  const autoEvery = $derived(count('summary_auto_every'));
  const autoIdle = $derived(count('summary_auto_idle'));
  const autoSave = $derived(chat.settings.summary_auto_save?.value === true);
  const connection = $derived(typeof chat.settings.summary_connection?.value === 'number' ? String(chat.settings.summary_connection.value) : '');

  // Take the stored text when it changes, unless there is unsaved typing to keep.
  function showStored() {
    const rev = stored?.rev ?? 0;
    if (rev === shownRev) return;
    // Typing in progress stays, and keeps the revision it started from.
    if (shownRev >= 0 && text !== shownContent) return;
    text = stored?.content ?? '';
    shownRev = rev;
    shownContent = text;
  }
  $effect(() => {
    void stored;
    untrack(showStored);
  });

  /**
   * The box now stands on `s`. `stored` may already be a newer one that came
   * in meanwhile (#622): show it, or, over typed text, leave it to be a
   * conflict on the next save.
   */
  function basedOn(s: StoredSummary) {
    shownRev = s.rev;
    shownContent = s.content;
    showStored();
  }

  // Start the draft editor from the job's text once, when it is ready.
  $effect(() => {
    const g = job;
    if (g && reviewing && g.id !== draftFor) {
      draftFor = g.id;
      draftText = g.output;
    }
  });

  $effect(() => {
    void http
      .get<Connection[]>('/api/connections')
      .then((c) => (connections = c))
      .catch(() => undefined);
  });

  function close() {
    sum.open = false;
  }

  async function run(fn: () => Promise<unknown>) {
    busy = true;
    try {
      await fn();
    } catch (e) {
      sum.error = errText(e);
    } finally {
      busy = false;
    }
  }

  async function save(force = false) {
    await run(async () => {
      const sent = text;
      const saved = await sum.save(sent, shownRev, force);
      if (saved) {
        // Text typed while the save was on its way stays.
        if (text === sent) text = saved.content;
        basedOn(saved);
        app.toast(t('summary.saved'), 'info');
      }
    });
  }

  async function setting(key: string, value: unknown) {
    try {
      await chat.setSetting(key, value);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  const when = (secs: number) => fmt.dateTime(secs * 1000);
</script>

<div class="modal" {@attach modal(close)} role="dialog" aria-modal="true" aria-labelledby="sp-title">
  <div class="dialog">
    <header>
      <h2 id="sp-title">{t('summary.title')}</h2>
      <button class="icon" onclick={close} aria-label={t('summary.close')}>✕</button>
    </header>

    {#if sum.error}<p class="error" role="alert">{sum.error}</p>{/if}

    {#if job && working}
      <section class="job" aria-live="polite">
        <p class="muted">{job.status === 'queued' ? t('summary.queued') : t('summary.writing')}</p>
        {#if job.catch_up && job.catch_up.total > 0}
          <p class="muted" data-testid="summary-progress">{t('summary.catchUp.progress', { done: job.catch_up.done, left: job.catch_up.total - job.catch_up.done, part: job.catch_up.chunk })}</p>
          <progress max={job.catch_up.total} value={job.catch_up.done}></progress>
        {/if}
        {#if job.output}<pre class="stream">{job.output}</pre>{/if}
        <div class="row"><button onclick={() => run(() => sum.stop())}>{t('summary.stop')}</button></div>
      </section>
    {:else if job && reviewing}
      <section class="job">
        <h3>{t('summary.draft')}</h3>
        {#if job.status === 'cancelled'}<p class="muted">{t('summary.stopped')}</p>{/if}
        {#if job.error}<p class="error">{t('summary.failed', { error: job.error })}</p>{/if}
        {#if job.catch_up && job.catch_up.done < job.catch_up.total}
          <p class="muted" data-testid="summary-progress">{t('summary.catchUp.stopped', { done: job.catch_up.done, total: job.catch_up.total })}</p>
        {:else if job.summary_left}<p class="muted">{t('summary.left', { count: job.summary_left })}</p>{/if}
        <p class="muted">{t('summary.draftHint')}</p>
        <textarea rows="8" aria-label={t('summary.draftLabel')} bind:value={draftText} onchange={() => sum.editDraft(draftText).catch(() => undefined)}></textarea>
        <div class="row">
          <button class="primary" disabled={busy || !draftText.trim()} onclick={() => run(() => sum.accept(draftText))}>{t('summary.accept')}</button>
          <button disabled={busy} onclick={() => run(() => sum.discard())}>{t('summary.discard')}</button>
        </div>
      </section>
    {:else if job && job.status === 'error' && job.error}
      <section class="job">
        <p class="error">{t('summary.failed', { error: job.error })}</p>
      </section>
    {/if}

    <section>
      {#if reach?.kind === 'count'}
        <p class="muted" data-testid="summary-reach">{t('summary.covers', { count: reach.count })}</p>
      {:else if reach?.kind === 'earlier'}
        <p class="muted" data-testid="summary-reach">{t('summary.coversEarlier')}</p>
      {:else if reach?.kind === 'none'}
        <p class="muted" data-testid="summary-reach">{t('summary.coversNone')}</p>
      {/if}
      {#if stored?.stale && !stored.cleared}<p class="warn" data-testid="summary-stale">{t('summary.stale')}</p>{/if}
      {#if stored?.cleared}<p class="muted">{t('summary.cleared')}</p>{/if}
      {#if stored && !stored.cleared}<p class="muted small">{stored.source === 'manual' ? t('summary.source.manual') : t('summary.source.generated')}</p>{/if}

      {#if sum.conflict}
        <div class="conflict" role="alert">
          <p>{t('summary.conflict')}</p>
          <h3>{t('summary.theirs')}</h3>
          <pre class="stream">{sum.conflict.theirs.content}</pre>
          <div class="row">
            <button disabled={busy} onclick={() => save(true)}>{t('summary.keepMine')}</button>
            <button
              disabled={busy}
              onclick={() => {
                const theirs = sum.conflict?.theirs;
                sum.conflict = null;
                if (!theirs) return;
                text = theirs.content;
                basedOn(theirs);
              }}>{t('summary.useTheirs')}</button>
          </div>
        </div>
      {/if}

      <textarea rows="8" aria-label={t('summary.text')} placeholder={t('summary.empty')} bind:value={text}></textarea>
      <div class="row">
        <button class="primary" disabled={busy || !dirty || !text.trim() || chat.head === null} onclick={() => save()}>{t('summary.save')}</button>
        <button disabled={busy || !stored || stored.cleared} onclick={() => run(() => sum.clear())}>{t('summary.clear')}</button>
        <span class="spacer"></span>
        <button disabled={busy || working || reviewing} title={t('summary.summarizeHint')} onclick={() => run(() => sum.summarize())}>{t('summary.summarize')}</button>
      </div>
    </section>

    <section>
      <h3>{t('summary.versions')}</h3>
      {#if sum.versions.length === 0}
        <p class="muted">{t('summary.noVersions')}</p>
      {:else}
        <ul class="versions">
          {#each sum.versions as v (v.rev)}
            <li>
              <span>{t('summary.versionLabel', { rev: v.rev })} · {when(v.created_at)}{v.cleared ? ` · ${t('summary.versionClear')}` : ''}</span>
              <span class="muted preview">{v.content.slice(0, 80)}</span>
              <button
                disabled={busy || v.rev === stored?.rev}
                aria-label={t('summary.restore') + ' ' + t('summary.versionLabel', { rev: v.rev })}
                onclick={() => run(async () => { await sum.restore(v.rev); app.toast(t('summary.restored'), 'info'); })}>{t('summary.restore')}</button>
            </li>
          {/each}
        </ul>
      {/if}
    </section>

    <details>
      <summary>{t('summary.settings')}</summary>
      <label class="check">
        <input type="checkbox" checked={hide} onchange={(e) => setting('summary_hide', e.currentTarget.checked)} />
        <span>{t('summary.hide')}</span>
      </label>
      <p class="muted small">{t('summary.hideHint')}</p>
      {#if hide}
        <label class="field">
          <span>{t('summary.keepNewest')}</span>
          <input type="number" min="1" max="10000" value={sum.keepNewest} onchange={(e) => setting('history_keep_newest', e.currentTarget.value === '' ? null : keepNewest(Number(e.currentTarget.value)))} />
        </label>
        <p class="muted small">{t('summary.keepNewestHint')}</p>
      {/if}
      <label class="field">
        <span>{t('summary.keepRecent')}</span>
        <input type="number" min="0" max="10000" value={sum.keepRecent} onchange={(e) => setting('summary_keep_recent', Math.max(0, Math.floor(Number(e.currentTarget.value) || 0)) || null)} />
      </label>
      <p class="muted small">{t('summary.keepRecentHint')}</p>
      <div class="field">
        <span>{t('summary.position')}</span>
        <Select
          value={position}
          label={t('summary.position')}
          options={[
            { value: 'before_history', label: t('summary.beforeHistory') },
            { value: 'depth', label: t('summary.atDepth') },
          ]}
          onchange={(v) => setting('summary_position', v)}
        />
      </div>
      {#if position === 'depth'}
        <label class="field">
          <span>{t('summary.depth')}</span>
          <input type="number" min="0" max="1000" value={depth} onchange={(e) => setting('summary_depth', Math.max(0, Math.floor(Number(e.currentTarget.value) || 0)))} />
        </label>
      {/if}
      <label class="field">
        <span>{t('summary.template')}</span>
        <input type="text" value={template} onchange={(e) => setting('summary_template', e.currentTarget.value || null)} />
      </label>
      <p class="muted small">{t('summary.templateHint', { marker: '{{summary}}' })}</p>
      <label class="field">
        <span>{t('summary.prompt')}</span>
        <textarea rows="4" value={prompt} onchange={(e) => setting('summary_prompt', e.currentTarget.value || null)}></textarea>
      </label>
      <p class="muted small">{t('summary.promptHint')}</p>
      <label class="field">
        <span>{t('summary.maxTokens')}</span>
        <input type="number" min="1" max="100000" value={maxTokens || ''} onchange={(e) => setting('summary_max_tokens', Math.max(0, Math.floor(Number(e.currentTarget.value) || 0)) || null)} />
      </label>
      <p class="muted small">{t('summary.maxTokensHint', { count: DEFAULT_MAX_TOKENS })}</p>
      <div class="field">
        <span>{t('summary.connection')}</span>
        <Select
          value={connection}
          label={t('summary.connection')}
          options={[{ value: '', label: t('summary.sameConnection') }, ...connections.map((c) => ({ value: String(c.id), label: c.name }))]}
          onchange={(v) => setting('summary_connection', v === '' ? null : Number(v))}
        />
      </div>
      <label class="field">
        <span>{t('summary.autoEvery')}</span>
        <input type="number" min="0" max="10000" value={autoEvery} data-testid="summary-auto-every" onchange={(e) => setting('summary_auto_every', Math.max(0, Math.floor(Number(e.currentTarget.value) || 0)) || null)} />
      </label>
      <label class="field">
        <span>{t('summary.autoIdle')}</span>
        <input type="number" min="0" max="100000" value={autoIdle} onchange={(e) => setting('summary_auto_idle', Math.max(0, Math.floor(Number(e.currentTarget.value) || 0)) || null)} />
      </label>
      <p class="muted small">{t('summary.autoHint')}</p>
      <label class="check">
        <input type="checkbox" checked={autoSave} onchange={(e) => setting('summary_auto_save', e.currentTarget.checked || null)} />
        <span>{t('summary.autoSave')}</span>
      </label>
      <p class="muted small">{t('summary.autoSaveHint')}</p>
    </details>
  </div>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(620px, 100%); max-height: 92%; overflow: hidden auto; display: grid; grid-template-columns: minmax(0, 1fr); gap: 12px; box-sizing: border-box; align-content: start; }
  header { display: flex; align-items: center; }
  h2 { margin: 0; font-size: var(--text-xl); flex: 1; }
  h3 { margin: 0 0 4px; font-size: var(--text-md); }
  section { display: grid; gap: 8px; min-width: 0; }
  textarea { width: 100%; box-sizing: border-box; resize: vertical; }
  p { margin: 0; }
  .small { font-size: var(--text-sm); }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .spacer { flex: 1; }
  .error { color: var(--danger); }
  .warn { color: var(--quote); }
  .stream { margin: 0; white-space: pre-wrap; overflow-wrap: anywhere; background: var(--bg-2); border-radius: var(--radius-sm); padding: 8px; font: inherit; max-height: 40vh; overflow: auto; }
  progress { width: 100%; }
  .conflict { border: 1px solid var(--accent); border-radius: var(--radius-md); padding: 8px; display: grid; gap: 6px; }
  .versions { list-style: none; margin: 0; padding: 0; display: grid; gap: 6px; }
  .versions li { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: 2px 8px; align-items: center; }
  .versions .preview { grid-column: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: var(--text-sm); }
  .versions button { grid-column: 2; grid-row: 1 / span 2; }
  details { display: grid; gap: 8px; }
  summary { cursor: pointer; font-size: var(--text-md); }
  .check { display: flex; gap: 8px; align-items: center; }
  .field { display: grid; gap: 4px; margin-top: 6px; }
  .field input[type='text'], .field input[type='number'] { width: 100%; box-sizing: border-box; }
</style>
