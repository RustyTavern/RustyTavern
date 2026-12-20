<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { renderBlock } from '../../lib/chat/markdown';

  let { src }: { src: string } = $props();
  // Parsed only when this block's own text changes (CHAT-19).
  const html = $derived(renderBlock(src));
</script>

<!-- markdown-it runs with html disabled, so message text cannot inject markup. -->
<div class="block">{@html html}</div>

<style>
  .block :global(p:last-child), .block :global(ul:last-child), .block :global(ol:last-child), .block :global(pre:last-child) { margin-bottom: 0; }
  :global(.block + .block) { margin-top: 0.6em; }
</style>
