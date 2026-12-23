<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The instruction for the next reply (AST-01), above the message box. The
     chat view owns the text and sends it with whichever reply is asked for
     next: Send, Reply, a member's button or "Write my reply" here. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import ExpandBox from '../ui/ExpandBox.svelte';

  interface Props {
    value: string;
    /** A reply is queued or being written, so another cannot be asked for. */
    busy: boolean;
    oninput: (v: string) => void;
    /** Enter: the same as the message box's own button. */
    onenter: () => void;
    onimpersonate: () => void;
    onclose: () => void;
  }
  let { value = $bindable(), busy, oninput, onenter, onimpersonate, onclose }: Props = $props();

  /** The server's limit (MAX_INSTRUCTION_CHARS). */
  const MAX = 4000;
  const coarse = window.matchMedia('(pointer: coarse)').matches;
  let box: HTMLTextAreaElement | undefined = $state();

  onMount(() => {
    // A restored instruction must not pull up the keyboard on a phone.
    if (!value) box?.focus();
  });

  function keydown(e: KeyboardEvent) {
    // Phones use the buttons; Enter adds a line there, as in the message box.
    if (e.key !== 'Enter' || e.shiftKey || coarse || e.isComposing) return;
    e.preventDefault();
    onenter();
  }
</script>

<div class="guide" role="group" aria-label={t('chat.guide.label')}>
  <div class="row">
    <ExpandBox label={t('chat.guide.label')} placement="beside"><textarea
      bind:this={box}
      bind:value
      rows="2"
      maxlength={MAX}
      aria-label={t('chat.guide.label')}
      placeholder={t('chat.guide.placeholder')}
      oninput={() => oninput(value)}
      onkeydown={keydown}
    ></textarea></ExpandBox>
    <button class="icon" aria-label={t('chat.guide.remove')} onclick={onclose}>✕</button>
  </div>
  <div class="row foot">
    <span class="muted">{t('chat.guide.hint')}</span>
    <button disabled={busy} onclick={onimpersonate}>{t('chat.composer.impersonate')}</button>
  </div>
</div>

<style>
  .guide { display: grid; gap: 4px; padding: 8px; border-top: 1px solid var(--border); background: var(--bg-2); }
  .row { display: flex; gap: 6px; align-items: flex-start; }
  .foot { align-items: center; font-size: var(--text-sm); }
  .foot span { flex: 1; }
  textarea { width: 100%; font: inherit; resize: none; }
</style>
