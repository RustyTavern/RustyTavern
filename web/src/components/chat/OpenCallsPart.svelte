<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The calls that wait for the user (EXT-03, EXT-05). -->
<script lang="ts">
  import type { RowContext } from '../../lib/chat/row';
  import ToolCallsPart from './ToolCallsPart.svelte';

  let { row }: { row: RowContext } = $props();
</script>

<ToolCallsPart {row} waiting />
