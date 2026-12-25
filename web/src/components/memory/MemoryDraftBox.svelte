<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- One memory the model is writing or wrote, about messages (MEM-02), from
     other memories (MEM-07) or about a topic (MEM-06): its text while it comes
     in, then the draft to change, save, write again or discard. An update of a
     topic is shown with its changes to the entry. Facts about a character
     (MEM-08) have a list instead. -->
<script lang="ts">
  import { untrack } from 'svelte';
  import ExpandBox from '../ui/ExpandBox.svelte';
  import Select from '../ui/Select.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import type { FullMemoryBook, MemoryDraft, MemoryMode, SavedMemoryDraft } from '../../lib/api/types';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { bookOptions, DraftEdit, stage } from '../../lib/memory/drafts.svelte';
  import { changes } from '../../lib/memory/diff';
  import { covered, type Messages, nameOf, partsOf } from '../../lib/memory/memory';
  import FactsReview from './FactsReview.svelte';
  import { askConfirm } from '../../lib/ui/dialog.svelte';

  interface Props {
    chat: ChatState;
    draft: MemoryDraft;
    books: FullMemoryBook[];
    messages: Messages | null;
  }
  let { chat, draft, books, messages }: Props = $props();

  const at = $derived(stage(draft));
  const range = $derived(draft.range ? covered({ chat_id: chat.id, ranges: [draft.range] }, chat.id, messages) : null);
  const topic = $derived(draft.topic);
  const facts = $derived(draft.facts);
  const combines = $derived(draft.range === null && !topic);
  /** The stored entry that a topic's draft updates. */
  const entry = $derived(topic?.entry_id != null ? (books.flatMap((b) => b.memories).find((m) => m.id === topic.entry_id) ?? null) : null);
  const sources = $derived(combines ? partsOf({ made_from: draft.sources }, books.find((b) => b.book.id === draft.book_id)?.memories ?? []) : []);
  const options = $derived(bookOptions(books, chat.id, t('memory.make.ownBook')));
  let edit = $state.raw<DraftEdit | null>(null);
  const pieces = $derived(entry && edit ? changes(entry.content, edit.content) : []);
  /** What the last save asked to settle first. */
  let asked = $state.raw<SavedMemoryDraft | null>(null);
  let error = $state('');
  /** No text, a topic without a name, or an update of an entry that is gone. */
  const cannotSave = $derived(!edit?.content.trim() || (!!topic && (topic.entry_id != null ? !entry : !edit.title.trim())));
  let busy = $state(false);

  // The text is there to change once the job has ended.
  $effect(() => {
    if (at !== 'review' || draft.facts) return;
    const e = untrack(() => new DraftEdit(draft));
    edit = e;
    void e.restore();
    return () => e.close();
  });
  $effect(() => edit?.keep());
  // A book deleted or moved since the job was asked for.
  $effect(() => {
    if (edit && !combines && !topic && !options.some((o) => o.value === edit!.book)) edit.book = '';
  });

  async function run(fn: () => Promise<unknown>) {
    busy = true;
    error = '';
    try {
      await fn();
    } catch (e) {
      error = errText(e);
    }
    busy = false;
  }

  const save = (ok = { changed: false, overlap: false }) =>
    run(async () => {
      const e = edit;
      if (!e) return;
      const to = (combines || topic ? books.find((b) => b.book.id === draft.book_id)?.book.name : options.find((o) => o.value === e.book)?.label) ?? '';
      const answer = await chat.memories.save(draft.generation.id, e.body(ok, entry?.rev ?? null));
      asked = answer.memory ? null : answer;
      if (!answer.memory) return;
      e.forget();
      app.toast(topic?.entry_id != null ? t('memory.topic.saved', { name: answer.memory.title }) : t('memory.draft.saved', { book: to }), 'info');
    });

  const rewrite = () =>
    run(async () => {
      if (edit?.dirty && !(await askConfirm(t('memory.draft.againConfirm'), { confirm: t('memory.draft.again') }))) return;
      await chat.memories.rewrite(draft.generation.id);
    });

  const discard = () =>
    run(async () => {
      await chat.memories.discard(draft.generation.id);
      edit?.forget();
    });
</script>

<section aria-label={facts ? t('memory.facts.label') : t('memory.draft.label')} data-testid="memory-draft">
  <div class="facts">
    <b>{#if facts}{at === 'waiting' ? t('memory.facts.waiting') : at === 'writing' ? t('memory.facts.writing', { name: facts.character }) : at === 'review' ? t('memory.facts.review', { name: facts.character }) : t('memory.facts.failed', { name: facts.character })}{:else}{at === 'waiting' ? t('memory.draft.waiting') : at === 'writing' ? t('memory.draft.writing') : at === 'review' ? t('memory.draft.review') : t('memory.draft.failed')}{/if}</b>
    <span class="muted">
      {#if topic}{topic.entry_id != null ? t('memory.topic.draftUpdate', { name: topic.name }) : t('memory.topic.draftNew', { name: topic.name })} · {t('memory.topic.read', { count: draft.sources.length })}{:else if combines}{sources.length ? t('memory.draft.sources', { names: sources.map((m) => nameOf(m)).join(', ') }) : t('memory.draft.sourcesGone')}{:else if range?.kind === 'gone'}{t('memory.range.gone')}{:else if range?.kind === 'here'}{range.from === range.to ? t('memory.range.one', { from: range.from }) : t('memory.range.many', { from: range.from, to: range.to })}{/if}
    </span>
  </div>
  {#if at === 'waiting' || at === 'writing'}
    {#if draft.generation.output && !facts}<div class="stream">{draft.generation.output}</div>{/if}
    <div class="row"><button disabled={busy} onclick={() => void run(() => chat.memories.stop(draft))}>{t('memory.draft.stop')}</button></div>
  {:else if at === 'review' && facts}
    <FactsReview {chat} {draft} {facts} {messages} />
  {:else if at === 'review' && topic?.nothing}
    <p>{t('memory.topic.nothing', { count: draft.sources.length, name: topic.name })}</p>
    {#if topic.left}<p>{t('memory.topic.nothingLeft', { count: topic.left })}</p>{/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <div class="row">
      {#if topic.left}<button class="primary" disabled={busy} onclick={() => void run(() => chat.memories.continueTopic(draft.generation.id))}>{t('memory.topic.more')}</button>{/if}
      <button disabled={busy} onclick={() => void discard()}>{t('common.action.dismiss')}</button>
    </div>
  {:else if at === 'review' && edit}
    {#if draft.generation.status === 'cancelled'}<p class="muted">{t('memory.draft.stopped')}</p>
    {:else if draft.generation.status === 'interrupted'}<p class="error">{t('memory.draft.interrupted')}</p>
    {:else if draft.cut}<p class="error">{t('memory.draft.limit')}</p>
    {:else if draft.generation.error}<p class="error">{t('memory.draft.cut', { error: draft.generation.error })}</p>{/if}
    {#if topic?.left}<p>{t('memory.topic.left', { count: topic.left })}</p>{/if}
    {#if topic?.entry_id != null}
      {#if entry}
        <div class="field">
          <span id="changes-{draft.generation.id}">{t('memory.topic.changes')}</span>
          <div class="stream" role="group" aria-labelledby="changes-{draft.generation.id}">{#each pieces as p}{#if p.kind === 'added'}<ins>{p.text}</ins>{:else if p.kind === 'removed'}<del>{p.text}</del>{:else}{p.text}{/if}{/each}</div>
        </div>
      {:else}<p class="error">{t('memory.topic.gone')}</p>{/if}
    {:else}
      <label class="field">
        <span>{topic ? t('memory.topic.name') : t('memory.edit.title')}</span>
        <input type="text" maxlength="200" bind:value={edit.title} />
      </label>
    {/if}
    <div class="field">
      <span aria-hidden="true">{t('memory.edit.text')}</span>
      <ExpandBox label={t('memory.edit.text')}>
        <textarea rows="6" aria-label={t('memory.edit.text')} bind:value={edit.content}></textarea>
      </ExpandBox>
    </div>
    {#if topic?.entry_id == null}
      <label class="field">
        <span>{t('memory.edit.keywords')}</span>
        <textarea rows="2" bind:value={edit.keywords}></textarea>
      </label>
      <div class="row">
        <span>{t('memory.mode.label')}</span>
        <Select
          value={edit.mode}
          label={t('memory.mode.label')}
          options={[
            { value: 'always', label: t('memory.mode.always') },
            { value: 'keyword', label: t('memory.mode.keyword') },
          ]}
          onchange={(v) => edit && (edit.mode = v as MemoryMode)}
        />
        {#if edit.mode === 'keyword' && !edit.keywords.trim()}<span class="muted">{t('memory.mode.noKeywords')}</span>{/if}
      </div>
    {/if}
    {#if !combines && !topic}
      <div class="row">
        <span>{t('memory.edit.book')}</span>
        <Select
          value={edit.book}
          label={t('memory.edit.book')}
          {options}
          onchange={(v) => {
            if (edit) edit.book = v;
            // Other memories may cover the messages there.
            asked = null;
          }}
        />
      </div>
    {/if}
    {#if asked}
      <div class="asked" role="alert">
        {#if asked.changed}<p>{topic ? t('memory.topic.changed') : combines ? t('memory.draft.sourcesChanged') : t('memory.draft.changed')}</p>{/if}
        {#if asked.overlaps.length}<p>{t('memory.draft.overlaps', { count: asked.overlaps.length, names: asked.overlaps.map((m) => nameOf(m)).join(', ') })}</p>{/if}
        <div class="row">
          <button disabled={busy || cannotSave} onclick={() => void save({ changed: asked!.changed, overlap: asked!.overlaps.length > 0 })}>{t('memory.draft.saveAnyway')}</button>
        </div>
      </div>
    {/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <div class="row">
      <button class="primary" disabled={busy || asked !== null || cannotSave} onclick={() => void save()}>{t('memory.draft.save')}</button>
      <button disabled={busy} title={combines || topic ? t('memory.draft.sourcesAgainHint') : t('memory.draft.againHint')} onclick={() => void rewrite()}>{t('memory.draft.again')}</button>
      <button disabled={busy} onclick={() => void discard()}>{t('memory.draft.discard')}</button>
    </div>
  {:else if at === 'failed'}
    <p class="error">{draft.generation.error ?? (draft.generation.status === 'interrupted' ? t('memory.draft.lost') : t('memory.draft.empty'))}</p>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <div class="row">
      <button disabled={busy} onclick={() => void rewrite()}>{t('memory.draft.retry')}</button>
      <button disabled={busy} onclick={() => void discard()}>{t('common.action.dismiss')}</button>
    </div>
  {/if}
</section>

<style>
  section { border: 1px solid var(--accent); border-radius: var(--radius-md); padding: 10px; display: grid; grid-template-columns: minmax(0, 1fr); gap: 8px; }
  p { margin: 0; overflow-wrap: anywhere; }
  .facts { display: flex; flex-wrap: wrap; gap: 2px 10px; align-items: baseline; }
  .error { color: var(--danger); }
  .field { display: grid; gap: 4px; }
  input, textarea { width: 100%; box-sizing: border-box; }
  textarea { resize: vertical; }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .stream { white-space: pre-wrap; overflow-wrap: anywhere; background: var(--bg-2); border-radius: var(--radius-sm); padding: 8px; max-height: 40vh; overflow: auto; }
  ins { color: var(--ok); }
  del { color: var(--danger); }
  .asked { border: 1px solid var(--border); border-radius: var(--radius-md); padding: 8px; display: grid; grid-template-columns: minmax(0, 1fr); gap: 8px; }
</style>
