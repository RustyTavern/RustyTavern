<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Pick one character and start a chat with them. -->
<script lang="ts">
  import { t } from '../lib/i18n/index.svelte';
  import { modal } from '../lib/ui/modal.svelte';
  import { app, errText } from '../lib/app.svelte';
  import { http, newOpId } from '../lib/api/http';
  import type { Created } from '../lib/api/types';
  import type { CharacterPick } from '../lib/chat/characters';
  import CharacterPicker from './CharacterPicker.svelte';

  let { onclose, oncreated }: { onclose: () => void; oncreated: (id: number) => void } = $props();

  let busy = $state(false);

  async function start(c: CharacterPick) {
    if (busy) return;
    busy = true;
    try {
      const r = await http.post<Created>('/api/chats', { op_id: newOpId(), character_id: c.id });
      await app.loadChats();
      oncreated(r.chat_id);
    } catch (e) {
      app.toast(errText(e), 'error');
      busy = false;
    }
  }
</script>

<div class="modal" {@attach modal(onclose)} role="dialog" aria-modal="true" aria-labelledby="nc-title">
  <div class="dialog">
    <h2 id="nc-title">{t('shell.newChat.title')}</h2>
    <p class="muted small">{t('shell.newChat.hint')}</p>
    <CharacterPicker onpick={(c) => void start(c)} />
    <div class="row"><button onclick={onclose}>{t('common.action.cancel')}</button></div>
  </div>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(440px, 100%); max-height: 90%; overflow-y: auto; display: grid; gap: 10px; }
  h2 { margin: 0; font-size: var(--text-2xl); }
  .small { font-size: var(--text-sm); margin: 0; }
  .row { display: flex; gap: 8px; justify-content: flex-end; }
</style>
