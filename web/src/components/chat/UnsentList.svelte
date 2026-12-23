<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Every message the server does not have yet, with its chat's name. -->
<script lang="ts">
  import { app } from '../../lib/app.svelte';
  import { unsent } from '../../lib/chat/unsent.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import UnsentMessage from './UnsentMessage.svelte';
</script>

<ul>
  {#each unsent.messages as m (m.op_id)}
    <li>
      <div class="muted chat">{m.chat_title || app.chatTitle(m.chat_id)}</div>
      <UnsentMessage {m} />
    </li>
  {/each}
</ul>

<style>
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 8px; text-align: left; }
  li { padding: 8px 10px; background: var(--user-bg); border-radius: var(--radius-md); }
  .chat { font-size: var(--text-sm); margin-bottom: 2px; }
</style>
