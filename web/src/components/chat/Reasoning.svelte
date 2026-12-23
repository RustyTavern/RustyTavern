<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { t } from '../../lib/i18n/index.svelte';
  import MessageBody from './MessageBody.svelte';

  let { text, streaming = false }: { text: string; streaming?: boolean } = $props();
  // Open while the model is thinking and nothing else has arrived; closed
  // otherwise, unless the user opens it (CHAT-08).
  let userOpen = $state<boolean | null>(null);
  const open = $derived(userOpen ?? streaming);
  // Opening or closing it from here fires `toggle` too; only a state that
  // differs from ours is the user's doing.
  function toggled(e: Event) {
    const now = (e.currentTarget as HTMLDetailsElement).open;
    if (now !== open) userOpen = now;
  }
  const words = $derived(text.trim() ? text.trim().split(/\s+/).length : 0);
</script>

<details class="reasoning" {open} ontoggle={toggled}>
  <summary>{streaming ? t('chat.reasoning.thinking') : t('chat.reasoning.thought')} <span class="muted">{t('chat.reasoning.words', { count: words })}</span></summary>
  {#if open}
    <div class="body"><MessageBody {text} {streaming} /></div>
  {/if}
</details>

<style>
  .reasoning { margin: 0 0 8px; border-left: 2px solid var(--border); padding-left: 10px; font-size: 0.92em; }
  summary { cursor: pointer; color: var(--muted); user-select: none; }
  .body { color: var(--muted); margin-top: 6px; }
</style>
