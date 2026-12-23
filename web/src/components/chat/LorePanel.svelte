<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import type { RowContext } from '../../lib/chat/row';
  import LoreUsed from './LoreUsed.svelte';

  let { row }: { row: RowContext } = $props();
</script>

<LoreUsed m={row.m} />
