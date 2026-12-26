<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The question behind askConfirm(), askChoice() and askText(): an in-app modal in place of
     the browser's confirm() and prompt(). -->
<script lang="ts">
  import { t } from '../lib/i18n/index.svelte';
  import { modal } from '../lib/ui/modal.svelte';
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
    <div class="modal" role={cur.kind === 'text' ? 'dialog' : 'alertdialog'} aria-modal="true" aria-labelledby="dlg-q" {@attach modal(() => cur.answer(cur.kind === 'confirm' ? false : null))}>
      <form
        class="dialog"
        {@attach trapFocus()}
        onsubmit={(e) => {
          e.preventDefault();
          cur.answer(cur.kind === 'confirm' ? true : cur.kind === 'choice' ? (cur.choices?.[0]?.value ?? null) : text);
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
          {#if cur.kind === 'choice'}
            {#each cur.choices ?? [] as c, i (c.value)}
              <button type="button" class={{ primary: i === 0 }} data-autofocus={i === 0 ? '' : undefined} onclick={() => cur.answer(c.value)}>{c.label}</button>
            {/each}
          {:else}
            <button type="submit" class="primary" data-autofocus={cur.kind === 'confirm' ? '' : undefined} disabled={cur.kind === 'text' && !text.trim()}>{cur.confirm ?? t('common.action.confirm')}</button>
          {/if}
        </div>
      </form>
    </div>
  {/key}
{/if}

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 40; padding: 12px; padding-bottom: calc(12px + var(--kb, 0px)); }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(440px, 100%); display: grid; gap: 12px; margin: 0; box-sizing: border-box; }
  p { margin: 0; white-space: pre-line; }
  label { display: grid; gap: 4px; }
  input { width: 100%; box-sizing: border-box; }
  .row { display: flex; gap: 8px; justify-content: flex-end; flex-wrap: wrap; }
  .primary { background: var(--accent); color: var(--bg); border: none; }
</style>
