<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What the "unsent" count opens. A refused message stays reachable here even
     when its chat is in the trash and cannot be opened. -->
<script lang="ts">
  import { app } from '../../lib/app.svelte';
  import { unsent } from '../../lib/chat/unsent.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { modal } from '../../lib/ui/modal.svelte';
  import UnsentList from './UnsentList.svelte';

  let { onclose }: { onclose: () => void } = $props();
  const other = $derived(Math.max(0, app.pendingOps - unsent.messages.length));
</script>

<div class="modal" {@attach modal(onclose)} role="dialog" aria-modal="true" aria-labelledby="unsent-title">
  <div class="dialog">
    <header>
      <h2 id="unsent-title">{t('chat.unsent.title')}</h2>
      <button class="icon" aria-label={t('common.action.close')} onclick={onclose}>✕</button>
    </header>
    {#if unsent.messages.length}<UnsentList />{:else if !other}<p class="muted">{t('chat.unsent.none')}</p>{/if}
    {#if other}<p class="muted">{t('chat.unsent.otherChanges', { count: other })}</p>{/if}
  </div>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(560px, 100%); max-height: 90%; overflow-y: auto; }
  header { display: flex; align-items: center; margin-bottom: 8px; }
  h2 { margin: 0; font-size: var(--text-2xl); flex: 1; }
</style>
