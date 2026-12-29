<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A grammar fix that changed too much to be saved without asking (#988):
     what it would change, to accept or reject. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { heldFix } from '../../lib/chat/grammar.svelte';
  import type { RowContext } from '../../lib/chat/row';
  import { t } from '../../lib/i18n/index.svelte';
  import { changes, markBreaks, phrases } from '../../lib/memory/diff';

  let { row }: { row: RowContext } = $props();

  const fix = $derived(heldFix(row.chat, row.m));
  const pieces = $derived(fix ? phrases(changes(fix.before.trim(), fix.after)) : []);
  let busy = $state(false);

  async function settle(accept: boolean) {
    if (!fix || busy) return;
    busy = true;
    try {
      if (accept) {
        await row.chat.fixes.accept(fix, row.m);
        app.toast(t('chat.grammar.review.accepted'), 'info');
      } else {
        const dropped = await row.chat.fixes.reject(fix);
        app.toast(t(dropped ? 'chat.grammar.review.rejected' : 'chat.grammar.review.elsewhere'), dropped ? 'info' : 'error');
      }
      // Closed, so that a later fix of this reply does not open by itself.
      if (row.isOpen('grammarReview')) row.toggle('grammarReview');
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }
</script>

{#if fix}
  <div class="review" role="region" aria-label={t('chat.grammar.review.region')}>
    <p class="muted">{fix.why} {t('chat.grammar.review.legend')}</p>
    <div class="diff">{#each pieces as p}{#if p.kind === 'added'}<ins>{markBreaks(p.text)}</ins>{:else if p.kind === 'removed'}<del>{markBreaks(p.text)}</del>{:else}{p.text}{/if}{/each}</div>
    <div class="foot">
      <button onclick={() => settle(false)} disabled={busy}>{t('chat.grammar.review.reject')}</button>
      <button class="primary" onclick={() => settle(true)} disabled={busy}>{t('chat.grammar.review.accept')}</button>
    </div>
  </div>
{/if}

<style>
  .review { display: grid; gap: 6px; margin: 4px 0 8px; padding: 6px 8px; border-radius: var(--radius-sm); background: var(--panel-2); font-style: normal; }
  p { margin: 0; font-size: var(--text-sm); }
  .diff { white-space: pre-wrap; overflow-wrap: anywhere; }
  ins { color: var(--ok); }
  del { color: var(--danger); }
  del + ins { margin-left: 0.25em; }
  .foot { display: flex; gap: 6px; justify-content: flex-end; }
</style>
