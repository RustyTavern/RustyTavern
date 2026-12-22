<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { reasoningOf, textOf } from '../../lib/chat/chat.svelte';
  import type { RowContext } from '../../lib/chat/row';
  import Reasoning from './Reasoning.svelte';

  let { row }: { row: RowContext } = $props();
  const text = $derived(reasoningOf(row.m));
</script>

{#if text}<Reasoning {text} streaming={row.streaming && !textOf(row.m)} />{/if}
