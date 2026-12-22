<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { textOf } from '../../lib/chat/chat.svelte';
  import type { RowContext } from '../../lib/chat/row';
  import MessageBody from './MessageBody.svelte';

  let { row }: { row: RowContext } = $props();
  const text = $derived(textOf(row.m));
</script>

{#if text || !row.streaming}<MessageBody {text} streaming={row.streaming && !!text} />{/if}
