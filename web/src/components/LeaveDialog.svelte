<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Closing an editor tab with unsaved changes (CHAT-21). -->
<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n/index.svelte';
  import { closable } from '../lib/ui/back.svelte';

  import type { LeaveChoice } from '../lib/ui/leave';

  const answer = (c: LeaveChoice) => app.leaving?.answer(c);
  // The name is shown bold, so the sentence is split around it.
  const question = $derived(t('shell.leave.question', { what: '\u0000' }).split('\u0000'));
  let saveBtn: HTMLButtonElement | undefined = $state();
  $effect(() => {
    if (app.leaving) saveBtn?.focus();
  });
</script>

{#if app.leaving}
  <div class="modal" role="alertdialog" aria-modal="true" aria-labelledby="leave-q" {@attach closable(() => answer('stay'))}>
    <div class="dialog">
      <p id="leave-q">{question[0]}<b>{app.leaving.what}</b>{question[1]}</p>
      <div class="row">
        <button bind:this={saveBtn} class="primary" onclick={() => answer('save')}>{t('shell.leave.save')}</button>
        <button class="danger" onclick={() => answer('discard')}>{t('shell.leave.discard')}</button>
        <button onclick={() => answer('stay')}>{t('shell.leave.stay')}</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .modal { position: fixed; inset: 0; background: rgb(0 0 0 / 0.6); display: grid; place-items: center; z-index: 35; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(440px, 100%); display: grid; gap: 12px; }
  p { margin: 0; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  .primary { background: var(--accent); color: var(--bg); border: none; }
  .danger { color: var(--danger, #e06c6c); }
</style>
