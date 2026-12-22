<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The labels in a message's header, from `lib/chat/tags/`. -->
<script lang="ts">
  import { messageTags, type RowContext } from '../../lib/chat/row';

  let { row }: { row: RowContext } = $props();
</script>

{#each messageTags as tag (tag.id)}
  {#if tag.shown(row)}
    {#if tag.component}
      <tag.component {row} />
    {:else if tag.panel}
      <button class="tag" aria-expanded={row.isOpen(tag.id)} title={tag.title?.(row)} onclick={() => row.toggle(tag.id)}>{tag.text?.(row)}</button>
    {:else}
      <span class={['tag', tag.tone]} title={tag.title?.(row)}>{tag.text?.(row)}</span>
    {/if}
  {/if}
{/each}

<style>
  .tag { font-size: var(--text-xs); padding: 0 6px; border-radius: var(--radius-sm); background: var(--panel-2); color: var(--muted); }
  .tag.warn { color: var(--quote); }
  .tag.err { color: var(--danger); }
  button.tag { border: none; cursor: pointer; font-style: normal; line-height: inherit; min-height: 0; }
  button.tag:hover, button.tag[aria-expanded='true'] { color: var(--text); }
</style>
