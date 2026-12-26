<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A chat's summary settings (#875): the value in use, marked where the
     chat has its own. The ones for all chats are on the Long chats page. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import LongChatRow from './LongChatRow.svelte';
  import { app } from '../../lib/app.svelte';
  import type { Connection } from '../../lib/api/types';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { connectionList } from '../../lib/connections/list';
  import { CHAT_KEYS, longChats, rowShown } from '../../lib/settings/longChats';

  let { chat }: { chat: ChatState } = $props();

  // The answer given with the switch in the prompt order can also be a
  // connection's or a preset's, which the chat's summary knows.
  const now = $derived({
    ...longChats(chat.settings, app.userSettings),
    ...(chat.summary.loaded && !('summary_auto_when_off' in chat.settings) ? { summary_auto_when_off: chat.summary.autoWhenOff } : {}),
  });
  let connections = $state.raw<Connection[]>([]);
  onMount(async () => {
    connections = await connectionList();
  });
</script>

<div class="rows">
  {#each CHAT_KEYS.filter((k) => rowShown(k, now)) as key (key)}
    <LongChatRow setting={key} {now} {chat} {connections} />
  {/each}
</div>

<style>
  .rows > :global(* + *) { border-top: 1px solid var(--border); }
</style>
