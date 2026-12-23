<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import type { RowContext } from '../../lib/chat/row';
  import MessageBody from './MessageBody.svelte';

  let { row }: { row: RowContext } = $props();
  const text = $derived(row.chat.shownText(row.m));
</script>

{#if text || !row.streaming}<MessageBody {text} streaming={row.streaming && !!text} />{/if}
