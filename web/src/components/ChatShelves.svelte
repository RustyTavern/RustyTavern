<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Make, rename and delete chat folders and collections (CHAT-11). -->
<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { createShelf, renameShelf, trashShelf, type ShelfKind } from '../lib/chat/organize';
  import { t } from '../lib/i18n/index.svelte';
  import { modal } from '../lib/ui/modal.svelte';
  import IconButton from './ui/IconButton.svelte';

  let { onclose }: { onclose: () => void } = $props();

  const KINDS = [
    { kind: 'folder', title: 'shell.organize.folder.title', about: 'shell.organize.folder.about', add: 'shell.organize.folder.new' },
    { kind: 'collection', title: 'shell.organize.collection.title', about: 'shell.organize.collection.about', add: 'shell.organize.collection.new' },
  ] as const satisfies readonly { kind: ShelfKind; title: string; about: string; add: string }[];
  const counts = $derived.by(() => {
    const n = { folder: new Map<number, number>(), collection: new Map<number, number>() };
    const add = (m: Map<number, number>, id: number) => m.set(id, (m.get(id) ?? 0) + 1);
    for (const c of app.chats) {
      if (c.folder_id !== null) add(n.folder, c.folder_id);
      for (const id of c.collection_ids) add(n.collection, id);
    }
    return n;
  });
</script>

<div class="modal" {@attach modal(onclose)} role="dialog" aria-modal="true" aria-labelledby="cs-title">
  <div class="dialog">
    <h2 id="cs-title">{t('shell.organize.title')}</h2>
    {#each KINDS as { kind, title, about, add } (kind)}
      {const shelves = $derived(kind === 'folder' ? app.chatFolders : app.chatCollections)}
      <section aria-labelledby="cs-{kind}">
        <div class="bar">
          <h3 id="cs-{kind}">{t(title)}</h3>
          <button onclick={() => void createShelf(kind)}>{t(add)}</button>
        </div>
        <p class="muted small">{t(about)}</p>
        {#if shelves.length}
          <ul>
            {#each shelves as s (s.id)}
              <li>
                <span class="name">{s.name}</span>
                <span class="muted small">{t('shell.organize.count', { count: counts[kind].get(s.id) ?? 0 })}</span>
                <IconButton icon="edit" label={t('shell.organize.rename', { name: s.name })} onclick={() => void renameShelf(kind, s)} />
                <IconButton icon="trash" danger label={t('shell.organize.delete', { name: s.name })} onclick={() => void trashShelf(kind, s)} />
              </li>
            {/each}
          </ul>
        {/if}
      </section>
    {/each}
    <div class="end"><button onclick={onclose}>{t('common.action.close')}</button></div>
  </div>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(440px, 100%); max-height: 90%; overflow-y: auto; display: grid; gap: 14px; }
  h2 { margin: 0; font-size: var(--text-2xl); }
  h3 { margin: 0; font-size: var(--text-lg); flex: 1; }
  .small { font-size: var(--text-sm); margin: 0; }
  section { display: grid; gap: 6px; }
  .bar, li { display: flex; align-items: center; gap: 8px; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 4px; }
  li { background: var(--bg-2); border-radius: var(--radius-md); padding: 2px 4px 2px 10px; }
  .name { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .end { display: flex; justify-content: flex-end; }
</style>
