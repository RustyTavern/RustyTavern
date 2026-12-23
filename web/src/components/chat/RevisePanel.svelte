<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What to change in the reply shown (AST-07). The revision becomes a new
     alternate reply; the one it starts from stays. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { clearDraft, loadDraft, saveDraft } from '../../lib/chat/drafts';
  import type { RowContext } from '../../lib/chat/row';
  import { t } from '../../lib/i18n/index.svelte';
  import ExpandBox from '../ui/ExpandBox.svelte';

  let { row }: { row: RowContext } = $props();

  /** The server's limit (MAX_INSTRUCTION_CHARS). */
  const MAX = 4000;
  const coarse = window.matchMedia('(pointer: coarse)').matches;
  const key = $derived(`revise:${row.m.id}`);
  let text = $state('');
  let asking = $state(false);
  let box: HTMLTextAreaElement | undefined = $state();

  onMount(async () => {
    box?.focus();
    const saved = await loadDraft(key);
    if (saved && !text) text = saved;
  });

  async function revise() {
    const instruction = text.trim();
    if (!instruction || asking) return;
    const draft = key;
    asking = true;
    // Refused: what was typed stays, and the chat says why.
    const ok = await row.revise(instruction);
    asking = false;
    if (!ok) return;
    clearDraft(draft);
    if (row.isOpen('revise')) row.toggle('revise');
  }

  function close() {
    clearDraft(key);
    row.toggle('revise');
  }

  function keydown(e: KeyboardEvent) {
    // Phones use the button; Enter adds a line there, as in the message box.
    if (e.key !== 'Enter' || e.shiftKey || coarse || e.isComposing) return;
    e.preventDefault();
    void revise();
  }
</script>

<div class="revise" role="group" aria-label={t('chat.revise.label')}>
  <ExpandBox label={t('chat.revise.label')} placement="beside"><textarea
    bind:this={box}
    bind:value={text}
    rows="2"
    maxlength={MAX}
    aria-label={t('chat.revise.label')}
    placeholder={t('chat.revise.placeholder')}
    oninput={() => saveDraft(key, text)}
    onkeydown={keydown}
  ></textarea></ExpandBox>
  <div class="foot">
    <span class="muted">{t('terms.swipe.reviseHint')}</span>
    <button onclick={close} disabled={asking}>{t('common.action.cancel')}</button>
    <button class="primary" onclick={revise} disabled={asking || !text.trim()}>{t('chat.revise.run')}</button>
  </div>
</div>

<style>
  .revise { display: grid; gap: 6px; margin: 2px 0 8px; }
  .foot { display: flex; gap: 6px; align-items: center; font-size: var(--text-sm); }
  .foot span { flex: 1; }
  textarea { width: 100%; font: inherit; resize: none; }
</style>
