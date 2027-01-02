<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What extensions draw under a message (EXT-12). -->
<script lang="ts">
  import type { RowContext } from '../../lib/chat/row';
  import { chatsInReach } from '../../lib/ext/current';
  import { registry } from '../../lib/ext/registry.svelte';
  import MessageView from './MessageView.svelte';

  let { row }: { row: RowContext } = $props();
  const any = $derived(registry.renderers.length > 0);
  // A hidden tab keeps its rows, but extensions only get chats on screen.
  const inReach = $derived(any && chatsInReach().includes(row.m.chat_id));
</script>

{#each registry.renderers as r (`${r.extension} ${r.id}`)}
  <MessageView renderer={r} m={row.m} chat={row.chat} {inReach} />
{/each}
