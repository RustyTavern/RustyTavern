<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- One kind of folder or collection: make, rename and delete them. -->
<script lang="ts">
  import type { Shelf } from '../lib/api/types';
  import { createShelf, renameShelf, trashShelf, type ShelfKind } from '../lib/chat/organize';
  import { t } from '../lib/i18n/index.svelte';
  import IconButton from './ui/IconButton.svelte';

  interface Props {
    kind: ShelfKind;
    title: string;
    about: string;
    /** The label of the button that makes one. */
    add: string;
    shelves: Shelf[];
    /** What to say about how much is in one. */
    count: (id: number) => string;
  }
  let { kind, title, about, add, shelves, count }: Props = $props();
</script>

<section aria-labelledby="cs-{kind}">
  <div class="bar">
    <h3 id="cs-{kind}">{title}</h3>
    <button onclick={() => void createShelf(kind)}>{add}</button>
  </div>
  <p class="muted small">{about}</p>
  {#if shelves.length}
    <ul>
      {#each shelves as s (s.id)}
        <li>
          <span class="name">{s.name}</span>
          <span class="muted small">{count(s.id)}</span>
          <IconButton icon="edit" label={t('shell.organize.rename', { name: s.name })} onclick={() => void renameShelf(kind, s)} />
          <IconButton icon="trash" danger label={t('shell.organize.delete', { name: s.name })} onclick={() => void trashShelf(kind, s)} />
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  h3 { margin: 0; font-size: var(--text-lg); flex: 1; }
  .small { font-size: var(--text-sm); margin: 0; }
  section { display: grid; gap: 6px; }
  .bar, li { display: flex; align-items: center; gap: 8px; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 4px; }
  li { background: var(--bg-2); border-radius: var(--radius-md); padding: 2px 4px 2px 10px; }
  .name { flex: 1; min-width: 0; overflow-wrap: anywhere; }
</style>
