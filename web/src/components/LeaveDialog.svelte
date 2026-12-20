<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Closing an editor tab with unsaved changes (CHAT-21). -->
<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { closable } from '../lib/ui/back.svelte';

  import type { LeaveChoice } from '../lib/ui/leave';

  const answer = (c: LeaveChoice) => app.leaving?.answer(c);
  let saveBtn: HTMLButtonElement | undefined = $state();
  $effect(() => {
    if (app.leaving) saveBtn?.focus();
  });
</script>

{#if app.leaving}
  <div class="modal" role="alertdialog" aria-modal="true" aria-labelledby="leave-q" {@attach closable(() => answer('stay'))}>
    <div class="dialog">
      <p id="leave-q"><b>{app.leaving.what}</b> has changes that are not saved.</p>
      <div class="row">
        <button bind:this={saveBtn} class="primary" onclick={() => answer('save')}>Save</button>
        <button class="danger" onclick={() => answer('discard')}>Discard changes</button>
        <button onclick={() => answer('stay')}>Keep editing</button>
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
