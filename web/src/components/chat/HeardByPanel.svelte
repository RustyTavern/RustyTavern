<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Changes who hears a message that is in the chat (#1155). -->
<script lang="ts">
  import type { RowContext } from '../../lib/chat/row';
  import { t } from '../../lib/i18n/index.svelte';
  import HeardBy from './HeardBy.svelte';

  let { row }: { row: RowContext } = $props();

  /** What was picked here; the message's own list until then. */
  let picked = $state.raw<number[] | null>(null);
  let saving = $state(false);
  const value = $derived(picked ?? row.m.heard_by ?? []);

  function close() {
    if (row.isOpen('heardBy')) row.toggle('heardBy');
  }

  async function save() {
    saving = true;
    // Refused: the chat says why, and shows the list the message has now.
    const ok = await row.chat.setHeardBy(row.m, value);
    saving = false;
    if (ok) close();
    else picked = null;
  }
</script>

<div class="panel">
  <HeardBy members={row.chat.members} author={row.m.author_kind === 'character' ? row.m.author_id : null} {value} onchange={(v) => (picked = v)} />
  <div class="foot">
    <button onclick={close} disabled={saving}>{t('common.action.cancel')}</button>
    <button class="primary" onclick={save} disabled={saving || picked === null}>{t('common.action.save')}</button>
  </div>
</div>

<style>
  .panel { display: grid; gap: 6px; margin: 2px 0 8px; font-style: normal; }
  .foot { display: flex; gap: 6px; justify-content: flex-end; font-size: var(--text-sm); }
</style>
