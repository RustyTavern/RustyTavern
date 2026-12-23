<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import type { RowContext } from '../../lib/chat/row';
  import MessageVersions from './MessageVersions.svelte';

  let { row }: { row: RowContext } = $props();
</script>

<MessageVersions m={row.m} chat={row.chat} />
