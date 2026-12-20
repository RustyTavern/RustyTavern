<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Lore entries in a prompt and why each one fired (PRM-08). Each entry
     opens in the editor of the book it belongs to. -->
<script lang="ts">
  import type { LoreUse } from '../../lib/api/types';
  import { canOpenLore, loreReason, openLoreEntry } from '../../lib/library/loreFocus.svelte';

  let { entries, onopen }: { entries: LoreUse[]; onopen?: () => void } = $props();
</script>

{#if entries.length === 0}
  <p class="muted small">No lore entries were used.</p>
{:else}
  <ul>
    {#each entries as u, i (i)}
      <li>
        {#if canOpenLore(u)}
          <button class="link" title="Open this entry in its lorebook" onclick={() => (openLoreEntry(u), onopen?.())}>{u.entry || 'Unnamed entry'}</button>
        {:else}
          <span class="name">{u.entry || 'Unnamed entry'}</span>
        {/if}
        <span class="muted small">{u.book}{u.character_id !== undefined ? ' (card lorebook)' : ''} · {loreReason(u)}</span>
      </li>
    {/each}
  </ul>
{/if}

<style>
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 2px; }
  li { display: flex; gap: 8px; align-items: baseline; flex-wrap: wrap; }
  p { margin: 0; }
  .small { font-size: 12px; }
  .name { font-weight: 600; }
  .link { background: none; border: none; color: var(--accent); padding: 0; cursor: pointer; font: inherit; font-weight: 600; text-align: left; }
  .link:hover { text-decoration: underline; }
</style>
