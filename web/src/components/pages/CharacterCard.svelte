<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { modal } from '../../lib/ui/modal.svelte';
  import { search } from '../../lib/chat/search.svelte';
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { http, qs } from '../../lib/api/http';
  import type { CharacterEntry, ChatSummary, TagInfo } from '../../lib/api/types';
  import { avatarUrl, library } from '../../lib/library/library.svelte';

  interface Props {
    character: CharacterEntry;
    tagById: Map<number, TagInfo>;
    onclose: () => void;
    onstar: () => void;
    /** Shown for a random pick: picks the next one. */
    onanother?: () => void;
  }
  let { character: c, tagById, onclose, onstar, onanother }: Props = $props();

  let chats = $state<ChatSummary[] | null>(null);
  let busy = $state(false);

  onMount(async () => {
    try {
      chats = await http.get<ChatSummary[]>('/api/chats' + qs({ character_id: c.id, limit: 50 }));
    } catch {
      chats = [];
    }
  });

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
        {#if c.creator}<div class="muted small">{t('library.card.by', { creator: c.creator })}</div>{/if}
        {#if c.tags.length}
          <div class="tags">
            {#each c.tags as id (id)}
              {#if tagById.get(id)}<span class="chip" style:--chip={tagById.get(id)?.color ?? undefined}>{tagById.get(id)?.name}</span>{/if}
            {/each}
          </div>
        {/if}
        <div class="actions">
          <button class="primary" disabled={busy} onclick={start}>{t('library.card.start')}</button>
          <button onclick={() => { app.open({ kind: 'character', id: c.id }); onclose(); }}>{t('common.action.edit')}</button>
          <button onclick={() => { search.open({ kind: 'character', id: c.id, name: c.name }); onclose(); }}>{t('library.card.searchChats')}</button>
          <button aria-pressed={c.favorite} onclick={onstar}>{c.favorite ? t('library.favorite') : t('library.notFavorite')}</button>
          {#if onanother}<button onclick={onanother}>{t('library.card.another')}</button>{/if}
          <button onclick={onclose}>{t('common.action.close')}</button>
        </div>
      </div>
    </div>

    <h3>{t('library.card.chats')}</h3>
    {#if chats === null}
      <p class="muted">{t('common.state.loading')}</p>
    {:else if chats.length === 0}
      <p class="muted">{t('library.card.none', { name: c.name })}</p>
    {:else}
      <ul>
        {#each chats as ch (ch.id)}
          <li>
            <button onclick={() => openChat(ch.id)}>
              <span class="t">{ch.title || t('library.card.untitled', { id: String(ch.id) })}</span>
              <span class="muted small">{t(ch.kind === 'group' ? 'library.card.metaGroup' : 'library.card.meta', { count: ch.message_count, when: when(ch.updated_at) })}</span>
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(640px, 100%); max-height: 90%; overflow-y: auto; display: grid; gap: 10px; align-content: start; }
  .head { display: flex; gap: 14px; flex-wrap: wrap; }
  .head img { width: 160px; aspect-ratio: 2 / 3; object-fit: cover; border-radius: var(--radius); }
  .info { flex: 1; min-width: 200px; display: grid; gap: 6px; align-content: start; }
  h2 { margin: 0; font-size: var(--text-3xl); }
  h3 { margin: 0; font-size: var(--text-lg); }
  .small { font-size: var(--text-sm); }
  .tags { display: flex; gap: 4px; flex-wrap: wrap; }
  .chip { font-size: var(--text-xs); padding: 1px 7px; border-radius: var(--radius); border: 1px solid var(--chip, var(--border)); }
  .actions { display: flex; gap: 6px; flex-wrap: wrap; margin-top: 6px; }
  ul { list-style: none; padding: 0; margin: 0; display: grid; gap: 4px; }
  li button { width: 100%; display: grid; text-align: left; gap: 2px; background: var(--bg-2); border: none; border-radius: var(--radius-md); padding: 6px 10px; }
  .t { font-weight: 600; }
</style>
