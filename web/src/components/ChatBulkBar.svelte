<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What to do with the chats picked in the chat list (CHAT-11). Picking a
     folder or collection does it at once. -->
<script lang="ts">
  import { app } from '../lib/app.svelte';
  import type { PlaceChange, Shelf } from '../lib/api/types';
  import type { ChatRow } from '../lib/chat/chatList';
  import { createShelf, organize, trashChats } from '../lib/chat/organize';
  import { t } from '../lib/i18n/index.svelte';
  import IconButton from './ui/IconButton.svelte';
  import Select from './ui/Select.svelte';

  interface Props {
    chats: ChatRow[];
    /** The collection the list shows, if any. */
    collection: Shelf | undefined;
    /** Every chat the list shows is picked. */
    all: boolean;
    onall: () => void;
    /** Called once the picked chats are where they were sent. */
    ondone: () => void;
  }
  let { chats, collection, all, onall, ondone }: Props = $props();

  let busy = $state(false);
  const off = $derived(busy || chats.length === 0);

  async function run(work: () => Promise<boolean>) {
    if (busy) return;
    busy = true;
    try {
      if (await work()) ondone();
    } finally {
      busy = false;
    }
  }

  const change = (c: PlaceChange, text: string) => run(async () => {
    const count = chats.length;
    if (!(await organize(chats, c))) return false;
    app.toast(t(text === '' ? 'shell.organize.movedOut' : c.op === 'move' ? 'shell.organize.moved' : c.op === 'collect' ? 'shell.organize.added' : 'shell.organize.removed', { count, name: text }));
    return true;
  });

  async function move(v: string) {
    if (v === 'none') return change({ op: 'move', folder_id: null }, '');
    const f = v === 'new' ? await createShelf('folder') : app.chatFolders.find((x) => String(x.id) === v);
    if (f) await change({ op: 'move', folder_id: f.id }, f.name);
  }

  async function collect(v: string) {
    const c = v === 'new' ? await createShelf('collection') : app.chatCollections.find((x) => String(x.id) === v);
    if (c) await change({ op: 'collect', collection_id: c.id }, c.name);
  }

  const options = (pick: string, shelves: Shelf[], end: { value: string; label: string }[]) => [
    { value: '', label: pick, disabled: true },
    ...shelves.map((s) => ({ value: String(s.id), label: s.name })),
    ...end,
  ];
</script>

<div class="bulk" role="toolbar" aria-label={t('shell.organize.toolbar')}>
  <div class="line">
    <label class="all"><input type="checkbox" checked={all} onchange={onall} /> {t('shell.organize.all')}</label>
    <span class="n" aria-live="polite">{t('shell.organize.selected', { count: chats.length })}</span>
    <IconButton icon="trash" danger label={t('shell.organize.trash')} disabled={off} onclick={() => void run(() => trashChats(chats))} />
  </div>
  <Select
    value=""
    label={t('shell.organize.moveTo')}
    disabled={off}
    options={options(t('shell.organize.moveTo'), app.chatFolders, [{ value: 'none', label: t('shell.organize.noFolder') }, { value: 'new', label: t('shell.organize.folder.newOption') }])}
    onchange={(v) => void move(v)}
  />
  <Select
    value=""
    label={t('shell.organize.addTo')}
    disabled={off}
    options={options(t('shell.organize.addTo'), app.chatCollections, [{ value: 'new', label: t('shell.organize.collection.newOption') }])}
    onchange={(v) => void collect(v)}
  />
  {#if collection}
    <button disabled={off} onclick={() => void change({ op: 'uncollect', collection_id: collection.id }, collection.name)}>{t('shell.organize.removeFrom', { name: collection.name })}</button>
  {/if}
</div>

<style>
  .bulk { display: flex; gap: 6px; flex-wrap: wrap; align-items: center; padding: 6px 8px; border-bottom: 1px solid var(--border); background: var(--panel); font-size: var(--text-md); }
  .bulk :global(.select) { flex: 1 1 120px; min-width: 0; }
  .line { flex: 1 0 100%; display: flex; align-items: center; gap: 6px; }
  .all { display: flex; align-items: center; gap: 6px; min-height: 36px; }
  .n { flex: 1; text-align: right; }
</style>
