<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The question behind askConfirm() and askText(): an in-app modal in place of
     the browser's confirm() and prompt(). -->
<script lang="ts">
  import { t } from '../lib/i18n/index.svelte';
  import { closable } from '../lib/ui/back.svelte';
  import { dialogs } from '../lib/ui/dialog.svelte';
  import { trapFocus } from '../lib/ui/focusTrap';

  const cur = $derived(dialogs.current);
  let text = $state('');
  $effect(() => {
    text = cur?.value ?? '';
  });
</script>

{#if cur}
  {#key cur.id}
    <div class="modal" role={cur.kind === 'confirm' ? 'alertdialog' : 'dialog'} aria-modal="true" aria-labelledby="dlg-q" {@attach closable(() => cur.answer(cur.kind === 'confirm' ? false : null))}>
      <form
        class="dialog"
        {@attach trapFocus()}
        onsubmit={(e) => {
          e.preventDefault();
          cur.answer(cur.kind === 'confirm' ? true : text);
        }}
      >
        {#if cur.kind === 'text'}
          <label>
            <span id="dlg-q">{cur.message}</span>
            <input bind:value={text} data-autofocus autocomplete="off" aria-label={cur.label ?? cur.message} />
          </label>
        {:else}
          <p id="dlg-q">{cur.message}</p>
        {/if}
        <div class="row">
          <button type="button" onclick={() => cur.answer(cur.kind === 'confirm' ? false : null)}>{t('common.action.cancel')}</button>
          <button type="submit" class="primary" data-autofocus={cur.kind === 'confirm' ? '' : undefined} disabled={cur.kind === 'text' && !text.trim()}>{cur.confirm ?? t('common.action.confirm')}</button>
        </div>
      </form>
    </div>
  {/key}
{/if}

<style>
  .modal { position: fixed; inset: 0; background: rgb(0 0 0 / 0.6); display: grid; place-items: center; z-index: 40; padding: 12px; padding-bottom: calc(12px + var(--kb, 0px)); }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(440px, 100%); display: grid; gap: 12px; margin: 0; box-sizing: border-box; }
  p { margin: 0; white-space: pre-line; }
  label { display: grid; gap: 4px; }
  input { width: 100%; box-sizing: border-box; }
  .row { display: flex; gap: 8px; justify-content: flex-end; flex-wrap: wrap; }
  .primary { background: var(--accent); color: var(--bg); border: none; }
</style>
