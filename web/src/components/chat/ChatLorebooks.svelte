<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The chat's lorebooks (PRM-09): what applies here, and the books this
     chat or its group attaches or turns off. -->
<script lang="ts">
  import { modal } from '../../lib/ui/modal.svelte';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import LorebookLinks from '../library/LorebookLinks.svelte';

  let { chat, onclose }: { chat: ChatState; onclose: () => void } = $props();
</script>

<div class="modal" {@attach modal(onclose)} role="dialog" aria-modal="true" aria-labelledby="cl-title">
  <div class="dialog">
    <header>
      <h2 id="cl-title">{t('lorebooks.title')}</h2>
      <button class="icon" onclick={onclose} aria-label={t('common.action.close')}>✕</button>
    </header>
    <LorebookLinks kind="chat" id={chat.id} groupId={chat.kind === 'group' ? chat.groupId : null} />
  </div>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(560px, 100%); max-height: 90%; overflow: hidden auto; display: grid; grid-template-columns: minmax(0, 1fr); gap: 10px; box-sizing: border-box; }
  header { display: flex; align-items: center; }
  h2 { margin: 0; font-size: var(--text-xl); flex: 1; }
</style>
