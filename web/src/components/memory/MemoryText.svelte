<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The title, text and keywords of a memory, new or stored (MEM-01), or the
     sentence of a fact or relationship (MEM-08). What
     is typed is kept on this device until it is saved or discarded. -->
<script lang="ts">
  import { onDestroy, onMount, untrack } from 'svelte';
  import ExpandBox from '../ui/ExpandBox.svelte';
  import { errText } from '../../lib/app.svelte';
  import type { Memory } from '../../lib/api/types';
  import { t } from '../../lib/i18n/index.svelte';
  import { MemoryEdit, type NewItem } from '../../lib/memory/edit.svelte';
  import { isItem } from '../../lib/memory/memory';

  interface Props {
    /** Null writes a new memory into `book`. */
    memory: Memory | null;
    book: number;
    /** Set for a new fact or relationship. */
    item?: NewItem | null;
    /** Whether there is unsaved text, for what is shown around this. */
    dirty?: boolean;
    onsaved?: () => void;
    /** Closes the form for a new memory. */
    oncancel?: () => void;
  }
  let { memory, book, item = null, dirty = $bindable(false), onsaved, oncancel }: Props = $props();

  // The form belongs to one memory: whoever shows it keys it by id.
  const edit = untrack(() => new MemoryEdit(memory, book, item));
  const kind = $derived(item?.kind ?? memory?.kind ?? 'memory');
  const short = $derived(isItem({ kind }));
  const unnamed = $derived(kind === 'relationship' && !edit.title.trim());
  let error = $state('');

  onMount(() => void edit.restore());
  onDestroy(() => edit.close());
  $effect(() => edit.keep());
  $effect(() => {
    edit.item = item;
  });
  $effect(() => {
    dirty = edit.dirty;
  });
  $effect(() => {
    const m = memory;
    if (m) untrack(() => edit.follow(m));
  });

  async function save(force = false) {
    error = '';
    try {
      if (await edit.save(force)) onsaved?.();
    } catch (e) {
      error = errText(e);
    }
  }

  function cancel() {
    edit.discard();
    oncancel?.();
  }
</script>

<div class="text">
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if edit.theirs}
    <div class="conflict" role="alert">
      <p>{t('memory.conflict.about')}</p>
      <h4>{t('memory.conflict.theirs')}</h4>
      <div class="theirs">
        {#if edit.theirs.title}<b>{edit.theirs.title}</b>{/if}
        <span>{edit.theirs.content}</span>
        {#if edit.theirs.keywords.length}<span class="muted">{edit.theirs.keywords.join(' · ')}</span>{/if}
      </div>
      <div class="row">
        <button disabled={edit.busy} onclick={() => save(true)}>{t('memory.conflict.keepMine')}</button>
        <button disabled={edit.busy} onclick={() => edit.takeTheirs()}>{t('memory.conflict.takeTheirs')}</button>
      </div>
    </div>
  {:else if edit.restored}
    <p class="muted small">{t('memory.edit.restored')}</p>
  {/if}
  {#if kind !== 'fact'}
    <label class="field">
      <span>{short ? t('memory.facts.with') : t('memory.edit.title')}</span>
      <input type="text" maxlength="200" bind:value={edit.title} />
    </label>
  {/if}
  {#if short}
    <label class="field">
      <span>{t('memory.facts.text')}</span>
      <textarea rows="2" maxlength="500" bind:value={edit.content}></textarea>
    </label>
  {:else}
    <div class="field">
      <span aria-hidden="true">{t('memory.edit.text')}</span>
      <ExpandBox label={t('memory.edit.text')}>
        <textarea rows="6" aria-label={t('memory.edit.text')} bind:value={edit.content}></textarea>
      </ExpandBox>
    </div>
    <label class="field">
      <span>{t('memory.edit.keywords')}</span>
      <textarea rows="2" bind:value={edit.keywords}></textarea>
    </label>
  {/if}
  <div class="row">
    <button class="primary" disabled={edit.busy || edit.theirs !== null || !edit.content.trim() || unnamed || !(edit.dirty || memory?.stale)} onclick={() => save()}>{t('memory.edit.save')}</button>
    {#if oncancel}
      <button disabled={edit.busy} onclick={cancel}>{t('memory.edit.cancelNew')}</button>
    {:else}
      <button disabled={edit.busy || !edit.dirty} onclick={cancel}>{t('memory.edit.cancel')}</button>
    {/if}
  </div>
</div>

<style>
  .text { display: grid; grid-template-columns: minmax(0, 1fr); gap: 8px; }
  p, h4 { margin: 0; }
  h4 { font-size: var(--text-sm); }
  .small { font-size: var(--text-sm); }
  .error { color: var(--danger); }
  .field { display: grid; gap: 4px; }
  input, textarea { width: 100%; box-sizing: border-box; }
  textarea { resize: vertical; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  .conflict { border: 1px solid var(--accent); border-radius: var(--radius-md); padding: 8px; display: grid; grid-template-columns: minmax(0, 1fr); gap: 6px; }
  .theirs { display: grid; gap: 4px; max-height: 30vh; overflow: auto; white-space: pre-wrap; overflow-wrap: anywhere; background: var(--bg-2); border-radius: var(--radius-sm); padding: 8px; }
</style>
