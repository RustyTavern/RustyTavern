<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { imagesOf } from '../../lib/chat/attachments';
  import type { RowContext } from '../../lib/chat/row';
  import MessageImages from './MessageImages.svelte';

  let { row }: { row: RowContext } = $props();
</script>

<MessageImages hashes={imagesOf(row.m)} />
