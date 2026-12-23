<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { modal } from '../../lib/ui/modal.svelte';
  import { search } from '../../lib/chat/search.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { http } from '../../lib/api/http';
  import type { CharacterEntry, CharacterNote, TagInfo } from '../../lib/api/types';
  import { type ChatSort, searchChats, sortChats } from '../../lib/chat/chatList';
  import { avatarUrl, library } from '../../lib/library/library.svelte';
  import { star } from '../../lib/library/actions';
  import CollectionPicker from '../library/CollectionPicker.svelte';
  import Select from '../ui/Select.svelte';
  import VirtualList from '../ui/VirtualList.svelte';

  interface Props {
    character: CharacterEntry;
    tagById: Map<number, TagInfo>;
    onclose: () => void;
    /** The creator page this is already on. */
    creatorShown?: boolean;
    /** Shown for a random pick: picks the next one. */
    onanother?: () => void;
  }
  let { character: c, tagById, onclose, creatorShown = false, onanother }: Props = $props();

  const SORTS = [
    { value: 'recent', label: 'library.card.sort.recent' },
    { value: 'name', label: 'library.card.sort.name' },
    { value: 'length', label: 'library.card.sort.length' },
  ] as const satisfies readonly { value: ChatSort; label: string }[];
  const ROW = 54;
  let q = $state('');
  let sort = $state<ChatSort>('recent');
  let busy = $state(false);
  const chats = $derived(app.chats.filter((ch) => ch.member_ids.includes(c.id)));
  const shown = $derived(sortChats(searchChats(chats, q), sort));

  let note = $state('');
  $effect(() => {
    http.get<CharacterNote>(`/api/characters/${c.id}/note`).then(
      (n) => (note = n.text),
      () => undefined,
    );
  });

  function openCreator(name: string) {
    app.open({ kind: 'creator', name });
    onclose();
  }

  async function start() {
    busy = true;
    try {
      const id = await library.startChat(c);
      await app.loadChats();
      app.open({ kind: 'chat', id });
      onclose();
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  function openChat(id: number) {
    app.open({ kind: 'chat', id });
    onclose();
  }

  function when(secs: number): string {
    return new Date(secs * 1000).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' });
  }
</script>


<div class="modal" {@attach modal(onclose)} role="dialog" aria-modal="true" aria-labelledby="cc-name">
  <div class="dialog">
    <div class="head">
      {#if avatarUrl(c.image, 'medium')}<img src={avatarUrl(c.image, 'medium')} alt="" />{/if}
      <div class="info">
        <h2 id="cc-name">{c.name}</h2>
        {#if c.creator}
          {const creator = $derived(c.creator)}
          {#if creatorShown}<div class="muted small">{t('library.card.by', { creator })}</div>
          {:else}<button class="by" title={t('collections.creator.open', { creator })} onclick={() => openCreator(creator)}>{t('library.card.by', { creator })}</button>{/if}
        {/if}
        {#if c.tags.length}
          <div class="tags">
            {#each c.tags as id (id)}
              {#if tagById.get(id)}<span class="chip" style:--chip={tagById.get(id)?.color ?? undefined}>{tagById.get(id)?.name}</span>{/if}
            {/each}
          </div>
        {/if}
        <CollectionPicker characterId={c.id} />
        <div class="actions">
          <button class="primary" disabled={busy} onclick={start}>{t('library.card.start')}</button>
          <button onclick={() => { app.open({ kind: 'character', id: c.id }); onclose(); }}>{t('common.action.edit')}</button>
          <button onclick={() => { search.open({ kind: 'character', id: c.id, name: c.name }); onclose(); }}>{t('library.card.searchChats')}</button>
          <button aria-pressed={c.favorite} onclick={() => void star(c)}>{c.favorite ? t('library.favorite') : t('library.notFavorite')}</button>
          {#if onanother}<button onclick={onanother}>{t('library.card.another')}</button>{/if}
          <button onclick={onclose}>{t('common.action.close')}</button>
        </div>
      </div>
    </div>

    {#if note.trim()}
      <h3>{t('collections.note.label')}</h3>
      <p class="note">{note}</p>
    {/if}

    <h3>{t('library.card.chats')}</h3>
    {#if !app.chatsLoaded}
      <p class="muted">{t('common.state.loading')}</p>
    {:else if chats.length === 0}
      <p class="muted">{t('library.card.none', { name: c.name })}</p>
    {:else}
      <div class="find">
        <input type="search" placeholder={t('library.card.findChat')} aria-label={t('library.card.findChat')} bind:value={q} />
        <Select value={sort} label={t('library.card.sortBy')} options={SORTS.map((k) => ({ value: k.value, label: t(k.label) }))} onchange={(v) => (sort = v as ChatSort)} />
      </div>
      {#if shown.length === 0}
        <p class="muted">{t('library.card.noMatch', { query: q })}</p>
      {:else}
        <div class="chats" role="list" style:height="min(45vh, {shown.length * ROW}px)">
          <VirtualList items={shown} key={(ch) => ch.id} estimate={ROW} overscan={400} bottom={false}>
            {#snippet row(ch)}
              <div class="chat" role="listitem">
                <button onclick={() => openChat(ch.id)}>
                  <span class="t">{ch.title || t('library.card.untitled', { id: String(ch.id) })}</span>
                  <span class="muted small">{t(ch.kind === 'group' ? 'library.card.metaGroup' : 'library.card.meta', { count: ch.message_count, when: when(ch.updated_at) })}</span>
                </button>
              </div>
            {/snippet}
          </VirtualList>
        </div>
      {/if}
    {/if}
  </div>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(640px, 100%); max-height: 90%; overflow-y: auto; display: grid; grid-template-columns: minmax(0, 1fr); gap: 10px; align-content: start; }
  .head { display: flex; gap: 14px; flex-wrap: wrap; }
  .head img { width: 160px; aspect-ratio: 2 / 3; object-fit: cover; border-radius: var(--radius); }
  .info { flex: 1; min-width: 200px; display: grid; gap: 6px; align-content: start; }
  h2 { margin: 0; font-size: var(--text-3xl); }
  h3 { margin: 0; font-size: var(--text-lg); }
  .small { font-size: var(--text-sm); }
  .by { justify-self: start; background: none; border: none; padding: 0; min-height: 28px; font-size: var(--text-sm); color: var(--accent); text-align: left; overflow-wrap: anywhere; }
  .note { margin: 0; white-space: pre-wrap; overflow-wrap: anywhere; font-size: var(--text-md); max-height: 20vh; overflow-y: auto; }
  .tags { display: flex; gap: 4px; flex-wrap: wrap; }
  .chip { font-size: var(--text-xs); padding: 1px 7px; border-radius: var(--radius); border: 1px solid var(--chip, var(--border)); }
  .actions { display: flex; gap: 6px; flex-wrap: wrap; margin-top: 6px; }
  .find { display: flex; gap: 6px; }
  .find input { flex: 1; min-width: 0; }
  .chat { padding-bottom: 4px; }
  .chat button { width: 100%; height: 50px; display: grid; align-content: center; text-align: left; gap: 2px; background: var(--bg-2); border: none; border-radius: var(--radius-md); padding: 6px 10px; }
  .t { font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>
