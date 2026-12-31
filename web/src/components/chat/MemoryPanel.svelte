<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The memory books that apply to a chat (MEM-01): its own, its group's and
     its characters', what they cost, and what the last prompt had no room
     for. On top are the memories the model writes or wrote (MEM-02). -->
<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import MemoryBookBox from '../memory/MemoryBookBox.svelte';
  import MemoryDraftBox from '../memory/MemoryDraftBox.svelte';
  import Select from '../ui/Select.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import type { ChatEventPayload, CreateMemoryBook, FullMemoryBook, GenerationEvent, MemoryLeftOut, Memory, SentRequest, SentSummary } from '../../lib/api/types';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { alwaysTokens, Messages } from '../../lib/memory/memory';
  import { attempt, onMemoryChange } from '../../lib/memory/ops';
  import { modal } from '../../lib/ui/modal.svelte';

  let { chat, onclose }: { chat: ChatState; onclose: () => void } = $props();

  let books = $state.raw<FullMemoryBook[] | null>(null);
  let messages = $state.raw<Messages | null>(null);
  let leftOut = $state.raw<MemoryLeftOut[]>([]);
  const why = { budget: 'memory.leftOut.budget', not_there: 'memory.leftOut.notThere', not_heard: 'memory.leftOut.notHeard' } as const;
  let error = $state('');
  let name = $state('');
  let place = $state('');
  let busy = $state(false);

  const own = $derived(`chat:${chat.id}`);
  const places = $derived([
    { value: own, label: t('memory.place.chat') },
    ...(chat.groupId !== null ? [{ value: `group:${chat.groupId}`, label: t('memory.place.group') }] : []),
    ...chat.activeMembers.map((m) => ({ value: `character:${m.character_id}`, label: t('memory.place.character', { name: m.name }) })),
  ]);
  const total = $derived((books ?? []).reduce((sum, b) => sum + alwaysTokens(b.memories, chat.id, messages), 0));
  const names = $derived((books ?? []).map((b) => ({ id: b.book.id, name: b.book.name })));

  /** Whom a fact in this book can be about. */
  function people(scope: string): { id: number; name: string }[] {
    const all = chat.activeMembers.map((m) => ({ id: m.character_id, name: m.name }));
    return scope.startsWith('character:') ? all.filter((p) => scope === `character:${p.id}`) : all;
  }

  // Answers can arrive in another order than they were asked for.
  let booksAsked = 0;
  let newest: Promise<void> = Promise.resolve();
  /** Resolves once the list shows everything stored before the call. */
  function load(): Promise<void> {
    return (newest = fetchBooks());
  }
  async function fetchBooks(): Promise<void> {
    const asked = ++booksAsked;
    try {
      const list = await http.get<FullMemoryBook[]>(`/api/chats/${chat.id}/memory`);
      if (asked !== booksAsked) return newest;
      books = list;
      error = '';
    } catch (e) {
      if (asked === booksAsked) error = errText(e);
    }
  }

  let treeAsked = 0;
  async function loadMessages(): Promise<void> {
    const asked = ++treeAsked;
    try {
      const tree = await chat.tree();
      if (asked === treeAsked) messages = new Messages(tree, chat.head);
    } catch (e) {
      if (asked === treeAsked) error = errText(e);
    }
  }

  let promptAsked = 0;
  async function loadLeftOut(): Promise<void> {
    const asked = ++promptAsked;
    try {
      const last = (await http.get<SentSummary[]>(`/api/chats/${chat.id}/requests`))[0];
      const sent = last ? await http.get<SentRequest>(`/api/generations/${last.generation_id}/request`) : null;
      if (asked === promptAsked) leftOut = sent?.request.memories_left_out ?? [];
    } catch (e) {
      if (asked === promptAsked) error = errText(e);
    }
  }

  // The message numbers matter only once a memory covers some of this chat.
  const covers = $derived(chat.memories.list.length > 0 || (books ?? []).some((b) => b.memories.some((m) => m.chat_id === chat.id || m.learned_from?.chat_id === chat.id || m.ended.some((e) => e.chat_id === chat.id))));
  $effect(() => {
    void chat.rev;
    void chat.head;
    if (covers) untrack(() => void loadMessages());
  });

  onMount(() => {
    void load();
    void loadLeftOut();
    const stopMemory = onMemoryChange(() => void load());
    const stopEvents = app.onAnyEvent((e) => {
      if (e.kind === 'chat') {
        const p = e.payload as ChatEventPayload;
        // Someone joining or leaving brings their books in or out.
        if (p.chat_id === chat.id && p.op === 'members_changed') void load();
      } else if (e.kind === 'generation') {
        const p = e.payload as GenerationEvent;
        if (p.op === 'finished' && p.generation.chat_id === chat.id) void loadLeftOut();
      }
    });
    return () => {
      stopMemory();
      stopEvents();
    };
  });

  let drafts: HTMLElement | undefined = $state();
  async function ask(start: () => Promise<unknown>): Promise<boolean> {
    if (!(await attempt(start))) return false;
    // It is written at the top, which can be far from the book.
    await tick();
    drafts?.lastElementChild?.scrollIntoView({ block: 'nearest' });
    return true;
  }

  /** The topic entries whose update is being written or waits for review. */
  const updating = $derived(chat.memories.list.flatMap((d) => d.topic?.entry_id ?? []));
  async function update(m: Memory): Promise<void> {
    await ask(async () => {
      if (!(await chat.memories.updateTopic(m.id))) app.toast(t(m.stale ? 'memory.topic.elsewhere' : 'memory.topic.current', { name: m.title }), 'info');
    });
  }

  async function make() {
    busy = true;
    const body: CreateMemoryBook = { op_id: newOpId(), name: name.trim(), scope: place || own };
    if (await attempt(() => http.post('/api/memory/books', body))) name = '';
    await load();
    busy = false;
  }
</script>

<div class="modal" {@attach modal(onclose)} role="dialog" aria-modal="true" aria-labelledby="mp-title">
  <div class="dialog">
    <header>
      <h2 id="mp-title">{t('memory.title')}</h2>
      <button class="icon" onclick={onclose} aria-label={t('memory.close')}>✕</button>
    </header>
    <p class="muted">{t('memory.intro')}</p>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    {#if !books}
      {#if !error}<p class="muted">{t('common.state.loading')}</p>{/if}
    {:else}
      {#if chat.memories.list.length}
        <div class="drafts" bind:this={drafts}>
          {#each chat.memories.list as d (d.generation.id)}
            <MemoryDraftBox {chat} draft={d} {books} {messages} />
          {/each}
        </div>
      {/if}
      {#if books.length === 0}
        <p>{t('memory.empty')}</p>
      {:else}
        <p data-testid="memory-tokens">{t('memory.tokens.total', { count: total })}{#if chat.kind === 'group'}{' '}<span class="muted">{t('memory.tokens.group')}</span>{/if}</p>
      {/if}
      {#if leftOut.length}
        <div class="left" data-testid="memory-left-out">
          <h3>{t('memory.leftOut.title')}</h3>
          <ul>
            {#each leftOut as m (m.memory_id)}
              <li>{t('memory.leftOut.item', { memory: m.memory, book: m.book })}: {t(why[m.why])}</li>
            {/each}
          </ul>
        </div>
      {/if}
      {#each books as b (b.book.id)}
        <MemoryBookBox full={b} chat={chat.id} {messages} books={names} people={people(b.book.scope)} {places} onreload={load} onleave={onclose} oncombine={(ids) => ask(() => chat.memories.combine(b.book.id, ids))} ontopic={(topic, keywords) => ask(() => chat.memories.startTopic(b.book.id, topic, keywords))} onupdate={update} {updating} />
      {/each}
      <form
        onsubmit={(e) => {
          e.preventDefault();
          void make();
        }}
      >
        <input type="text" maxlength="200" aria-label={t('memory.book.name')} placeholder={t('memory.book.name')} bind:value={name} />
        <Select value={place || own} label={t('memory.book.place')} options={places} onchange={(v) => (place = v)} />
        <button type="submit" disabled={busy || !name.trim()}>{t('memory.book.make')}</button>
      </form>
    {/if}
  </div>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(680px, 100%); max-height: 92%; overflow: hidden auto; display: grid; grid-template-columns: minmax(0, 1fr); gap: 12px; box-sizing: border-box; align-content: start; }
  header { display: flex; align-items: center; }
  h2 { margin: 0; font-size: var(--text-xl); flex: 1; }
  h3 { margin: 0; font-size: var(--text-md); }
  p { margin: 0; }
  .error { color: var(--danger); }
  .drafts { display: grid; grid-template-columns: minmax(0, 1fr); gap: 12px; }
  .left { border: 1px solid var(--border); border-radius: var(--radius-md); padding: 8px 10px; font-size: var(--text-md); }
  .left ul { margin: 4px 0 0; padding-left: 18px; overflow-wrap: anywhere; }
  form { display: flex; flex-wrap: wrap; gap: 6px; }
  form input { flex: 1; min-width: 10em; }
</style>
