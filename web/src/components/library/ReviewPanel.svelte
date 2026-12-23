<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Card review (LIB-17): the model looks for contradictions and gaps in a
     card, unsaved changes included. Nothing changes until a suggestion is
     accepted, which saves a new version. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, http, newOpId } from '../../lib/api/http';
  import type { AcceptFinding, CardFinding, CardReview, CardReviewState, CharacterView, DismissFinding, Generation, Rev, StartCardReview } from '../../lib/api/types';
  import { queue } from '../../lib/chat/generation.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import type { Fields } from '../../lib/library/editor';
  import { library } from '../../lib/library/library.svelte';

  let { id, view, changes, saving, label, empty, onsave, onaccepted, onstale }: {
    id: number;
    view: CharacterView;
    /** Unsaved changes, as the patch a save would send. */
    changes: Fields;
    saving: boolean;
    label: (field: string) => string;
    /** Whether a field is empty in the editor. */
    empty: (field: string) => boolean;
    onsave: () => Promise<void>;
    /** The card was changed by accepting; `before` is that field as it was. */
    onaccepted: (field: string, before: Fields) => Promise<void>;
    onstale: () => Promise<void>;
  } = $props();

  let review = $state<CardReview | null>(null);
  let busy = $state(false);

  const dirty = $derived(Object.keys(changes).length > 0);
  const job = $derived(review?.generation ?? null);
  const active = $derived(!!job && (job.status === 'queued' || job.status === 'running' || job.status === 'waiting'));
  const open = $derived((review?.findings ?? []).filter((f) => f.state === 'open'));
  const accepted = $derived((review?.findings ?? []).filter((f) => f.state === 'accepted'));
  /** Empty fields no suggestion is waiting to fill. */
  const missing = $derived((review?.missing ?? []).filter((f) => empty(f) && !open.some((o) => o.field === f && o.replace)));

  let asked = 0;
  async function load() {
    const mine = ++asked;
    try {
      const r = await http.get<CardReviewState>(`/api/characters/${id}/review`);
      // A later request has fresher news.
      if (mine === asked) review = r.review;
    } catch {
      // The editor works without it; the buttons show their own errors.
    }
  }

  // Again when the job moves on, on any device, and when the card changes:
  // a suggestion may no longer fit it.
  $effect(() => {
    void library.reviews[id];
    void view.rev;
    void load();
  });

  async function act(fn: () => Promise<void>) {
    if (busy) return;
    busy = true;
    try {
      await fn();
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') await onstale().catch(() => undefined);
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
      await load();
    }
  }

  const start = () =>
    act(async () => {
      const body: StartCardReview = { op_id: newOpId(), base_rev: view.rev, fields: $state.snapshot(changes) as StartCardReview['fields'] };
      await http.post<Generation>(`/api/characters/${id}/review`, body);
    });

  const accept = (f: CardFinding) =>
    act(async () => {
      if (!job || !f.field) return;
      const before = $state.snapshot(view.fields) as Fields;
      const body: AcceptFinding = { op_id: newOpId(), base_rev: view.rev, generation_id: job.id, index: f.index };
      await http.post<Rev>(`/api/characters/${id}/review/accept`, body);
      await onaccepted(f.field, before);
    });

  const dismiss = (f: CardFinding) =>
    act(async () => {
      if (!job) return;
      const body: DismissFinding = { op_id: newOpId(), generation_id: job.id, index: f.index };
      await http.post(`/api/characters/${id}/review/dismiss`, body);
    });

  const close = () =>
    act(async () => {
      if (job) await http.post(`/api/generations/${job.id}/used`, { op_id: newOpId() });
    });

  const stop = () => act(async () => void (job && (await queue.cancel(job))));

  const KIND = {
    contradiction: 'library.review.kind.contradiction',
    missing: 'library.review.kind.missing',
    problem: 'library.review.kind.problem',
  } as const;
</script>

<section class="review" aria-label={t('library.review.title')}>
  <div class="row">
    <h3>{t('library.review.title')}</h3>
    <span class="grow"></span>
    {#if active}
      <span class="muted small" role="status">{job?.status === 'queued' ? t('library.review.queued') : t('library.review.running')}</span>
      <button onclick={stop} disabled={busy}>{t('library.review.stop')}</button>
    {:else}
      {#if review}<button onclick={close} disabled={busy}>{t('library.review.close')}</button>{/if}
      <button onclick={start} disabled={busy || saving}>{review ? t('library.review.again') : t('library.review.start')}</button>
    {/if}
  </div>

  {#if !review}
    <p class="muted small">{t('library.review.hint')}</p>
  {:else if !active}
    {#if job?.error}
      <p class="error small" role="alert">{job.error}</p>
    {:else if job?.status === 'cancelled' || job?.status === 'interrupted'}
      <p class="muted small">{t('library.review.cut')}</p>
    {:else if !review.readable}
      <p class="small" role="alert">{t('library.review.unreadable')}</p>
      {#if job?.output}<details><summary class="small">{t('library.review.answer')}</summary><pre>{job.output}</pre></details>{/if}
    {:else if !review.findings.length}
      <p class="small">{t('library.review.nothing')}</p>
    {:else if !open.length}
      <p class="small">{t('library.review.settled')}</p>
    {/if}
    {#if missing.length}<p class="small">{t('library.review.empty', { fields: missing.map(label).join(', ') })}</p>{/if}
    {#if dirty && open.some((f) => f.replace !== null)}
      <div class="row small">
        <span>{t('library.review.saveFirst')}</span>
        <button onclick={() => onsave()} disabled={saving}>{t('common.action.save')}</button>
      </div>
    {/if}

    {#if open.length}
      <ul>
        {#each open as f (f.index)}
          <li>
            <div class="row">
              <b>{t(KIND[f.kind])}</b>
              {#if f.field}<span class="muted small">{label(f.field)}</span>{/if}
            </div>
            <p>{f.problem}</p>
            {#if f.replace !== null}
              <div class="cmp">
                {#if f.find}<div><span class="muted small">{t('library.review.now')}</span><pre>{f.find}</pre></div>{/if}
                <div><span class="muted small">{t('library.review.suggested')}</span><pre>{f.replace || t('library.review.remove')}</pre></div>
              </div>
              {#if !f.applies && !dirty}<p class="muted small">{t('library.review.noFit')}</p>{/if}
            {/if}
            <div class="row">
              {#if f.replace !== null}<button class="primary" onclick={() => accept(f)} disabled={busy || dirty || saving || !f.applies}>{t('library.review.accept')}</button>{/if}
              <button onclick={() => dismiss(f)} disabled={busy}>{t('common.action.dismiss')}</button>
            </div>
          </li>
        {/each}
      </ul>
    {/if}
    {#if accepted.length}<p class="muted small">{t('library.review.accepted', { count: accepted.length })}</p>{/if}
  {/if}
</section>

<style>
  .review { display: grid; gap: 8px; border: 1px solid var(--border); border-radius: var(--radius); padding: 10px; }
  h3 { margin: 0; font-size: var(--text-base); }
  p { margin: 0; overflow-wrap: anywhere; }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .grow { flex: 1; }
  .small { font-size: var(--text-sm); }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 10px; }
  li { display: grid; gap: 6px; border-left: 3px solid var(--border); padding-left: 8px; }
  .cmp { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(220px, 100%), 1fr)); gap: 8px; }
  pre { white-space: pre-wrap; overflow-wrap: anywhere; max-height: 220px; overflow: auto; margin: 2px 0 0; font: inherit; font-size: var(--text-md); background: var(--bg-2); padding: 6px; border-radius: var(--radius-sm); }
</style>
