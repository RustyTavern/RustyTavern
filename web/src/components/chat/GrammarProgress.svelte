<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- How many messages of this chat still have their grammar fixed, with one
     stop for all of them (#989). -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { fixesLeft } from '../../lib/chat/grammar.svelte';
  import { t } from '../../lib/i18n/index.svelte';

  let { chat }: { chat: ChatState } = $props();

  const left = $derived(fixesLeft(chat.id));

  async function stop() {
    try {
      await chat.fixes.stop();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }
</script>

{#if left > 0}
  <div class="notice" data-testid="grammar-progress">
    <span>{t('chat.grammar.left', { count: left })}</span>
    <button onclick={() => void stop()}>{t('chat.grammar.stop')}</button>
  </div>
{/if}

<style>
  .notice { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; padding: 8px 14px; font-size: var(--text-md); }
</style>
