<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The box to edit a message in. What is typed is kept as a draft until it
     is saved or cancelled. -->
<script lang="ts">
  import { tick, untrack } from 'svelte';
  import type { Message } from '../../lib/api/types';
  import { textOf, type ChatState } from '../../lib/chat/chat.svelte';
  import { clearDraft, loadDraft, saveDraft } from '../../lib/chat/drafts';
  import { t } from '../../lib/i18n/index.svelte';
  import ExpandBox from '../ui/ExpandBox.svelte';
  import LiveTextarea from './LiveTextarea.svelte';

  let { m, chat, ondone }: { m: Message; chat: ChatState; ondone: () => void } = $props();

  const key = $derived(`edit:${m.id}`);
  let draft = $state('');
  /** The box shows once the draft is in it, so nothing typed is replaced. */
  let ready = $state(false);
  let saving = $state(false);
  let box = $state<HTMLElement>();

  $effect(() => untrack(() => void start()));

  async function start() {
    draft = (await loadDraft(key)) || textOf(m);
    ready = true;
    // Ready to type, with the cursor after the text.
    await tick();
    const area = box?.querySelector('textarea');
    area?.focus();
    area?.setSelectionRange(area.value.length, area.value.length);
  }

  async function save() {
    saving = true;
    const ok = await chat.edit(m, draft);
    saving = false;
    if (ok) close();
  }

  function close() {
    clearDraft(key);
    ondone();
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey) && !saving) {
      e.preventDefault();
      void save();
    }
  }
</script>

{#if ready}
  <div class="edit" bind:this={box}>
    <ExpandBox label={t('chat.message.editLabel')} placement="beside"><LiveTextarea bind:value={draft} maxRows={16} label={t('chat.message.editLabel')} oninput={(v) => saveDraft(key, v)} {onkeydown} /></ExpandBox>
    <div class="edit-actions">
      <button onclick={close} disabled={saving}>{t('common.action.cancel')}</button>
      <button class="primary" onclick={save} disabled={saving}>{saving ? t('common.state.saving') : t('common.action.save')}</button>
    </div>
  </div>
{/if}

<style>
  .edit { display: grid; gap: 6px; }
  .edit-actions { display: flex; gap: 6px; justify-content: flex-end; }
</style>
