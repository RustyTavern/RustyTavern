<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { splitBlocks } from '../../lib/chat/markdown';
  import Block from './Block.svelte';

  let { text, streaming = false }: { text: string; streaming?: boolean } = $props();
  const blocks = $derived(splitBlocks(text));
</script>

<!-- Keyed by position: a finished block keeps its text, so it is not redrawn
     while the last one grows. -->
<div class={['md', { streaming }]}>
  {#each blocks as b, i (i)}
    <Block src={b} />
  {/each}
  {#if streaming}<span class="caret" aria-hidden="true"></span>{/if}
</div>

<style>
  .caret { display: inline-block; width: 0.5em; height: 1em; vertical-align: text-bottom; background: var(--accent); opacity: 0.7; animation: blink 1s steps(2) infinite; }
  @keyframes blink { 50% { opacity: 0; } }
</style>
