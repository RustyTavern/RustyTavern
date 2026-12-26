<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Asks which book a memory of the selected messages goes to (MEM-02), or
     about whom to find facts in them (MEM-08), and says which messages the
     model reads, before it starts. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import Select from '../ui/Select.svelte';
  import { errText } from '../../lib/app.svelte';
  import { http } from '../../lib/api/http';
  import type { FullMemoryBook } from '../../lib/api/types';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { bookOptions } from '../../lib/memory/drafts.svelte';
  import { covered, Messages } from '../../lib/memory/memory';
  import { modal } from '../../lib/ui/modal.svelte';

  interface Props {
    chat: ChatState;
    /** The messages from the first selected to the last, in path order. */
    ids: number[];
    /** Some of them were not selected. */
    gaps: boolean;
    /** Find facts instead of writing a memory. */
    facts?: boolean;
    onclose: () => void;
    onstarted: () => void;
  }
  let { chat, ids, gaps, facts = false, onclose, onstarted }: Props = $props();

  let books = $state.raw<FullMemoryBook[] | null>(null);
  let messages = $state.raw<Messages | null>(null);
  let book = $state('');
  let picked = $state('');
  let error = $state('');
  let busy = $state(false);

  const range = $derived({ first: ids[0]!, last: ids[ids.length - 1]! });
  const numbers = $derived(covered({ chat_id: chat.id, ranges: [range] }, chat.id, messages));
  const people = $derived(chat.activeMembers.map((m) => ({ value: String(m.character_id), label: m.name })));
  const who = $derived(picked || (people[0]?.value ?? ''));
  const hidden = $derived(chat.messages.filter((m) => m.hidden && ids.includes(m.id)).length);

  onMount(async () => {
    try {
      const [b, tree] = await Promise.all([http.get<FullMemoryBook[]>(`/api/chats/${chat.id}/memory`), chat.tree()]);
      messages = new Messages(tree, chat.head);
      books = b;
    } catch (e) {
      error = errText(e);
    }
  });

  async function start() {
    busy = true;
    error = '';
    try {
      if (facts) await chat.memories.findFacts(range, Number(who));
      else await chat.memories.start(range, book === '' ? null : Number(book));
      onstarted();
    } catch (e) {
      error = errText(e);
    }
    busy = false;
  }
</script>

<div class="modal" {@attach modal(onclose)} role="dialog" aria-modal="true" aria-labelledby="mm-title">
  <div class="dialog">
    <h2 id="mm-title">{facts ? t('memory.facts.makeTitle') : t('memory.make.title')}</h2>
    <p data-testid="memory-range">
      {#if numbers?.kind === 'here'}{numbers.from === numbers.to ? t('memory.range.one', { from: numbers.from }) : t('memory.range.many', { from: numbers.from, to: numbers.to })}{:else}{t('memory.make.count', { count: ids.length })}{/if}
    </p>
    {#if gaps}<p>{t('memory.make.gaps')}</p>{/if}
    {#if hidden}<p class="muted">{t('memory.make.hidden', { count: hidden })}</p>{/if}
    {#if facts}
      <div class="field">
        <span aria-hidden="true">{t('memory.facts.character')}</span>
        <Select value={who} label={t('memory.facts.character')} options={people} disabled={people.length < 2} onchange={(v) => (picked = v)} />
      </div>
    {:else if books}
      <div class="field">
        <span aria-hidden="true">{t('memory.edit.book')}</span>
        <Select value={book} label={t('memory.edit.book')} options={bookOptions(books, chat.id, t('memory.make.ownBook'))} onchange={(v) => (book = v)} />
      </div>
    {:else if !error}
      <p class="muted">{t('common.state.loading')}</p>
    {/if}
    <p class="muted">{facts ? t('memory.facts.makeAbout') : t('memory.make.about')}</p>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <div class="row">
      <button onclick={onclose}>{t('common.action.cancel')}</button>
      <button class="primary" disabled={busy || (facts ? !who : !books)} onclick={() => void start()}>{facts ? t('memory.facts.make') : t('memory.make.start')}</button>
    </div>
  </div>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(460px, 100%); max-height: 92%; overflow: hidden auto; display: grid; grid-template-columns: minmax(0, 1fr); gap: 10px; box-sizing: border-box; align-content: start; }
  h2 { margin: 0; font-size: var(--text-xl); }
  p { margin: 0; overflow-wrap: anywhere; }
  .error { color: var(--danger); }
  .field { display: grid; gap: 4px; }
  .row { display: flex; gap: 8px; justify-content: flex-end; flex-wrap: wrap; }
</style>
