<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What /help shows: every slash command with its line of help (UI-07). -->
<script lang="ts">
  import { allCommands } from '../../lib/chat/commands';
  import { t } from '../../lib/i18n/index.svelte';
  import { modal } from '../../lib/ui/modal.svelte';

  let { onclose }: { onclose: () => void } = $props();
</script>

<div class="modal" {@attach modal(onclose)} role="dialog" aria-modal="true" aria-labelledby="ch-title">
  <div class="dialog">
    <header>
      <h2 id="ch-title">{t('chat.help.title')}</h2>
      <button class="icon" aria-label={t('common.action.close')} onclick={onclose}>✕</button>
    </header>
    <p class="muted">{t('chat.help.intro')}</p>
    <dl>
      {#each allCommands() as c (c.name)}
        <dt>
          <code>{c.usage}</code>
          {#each c.aliases as a (a)}{' '}<span class="alias"><span class="muted">{t('chat.help.or')}</span> <code>/{a}</code></span>{/each}
        </dt>
        <dd>{c.help}</dd>
      {/each}
    </dl>
  </div>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(560px, 100%); max-height: 90%; overflow-y: auto; }
  header { display: flex; align-items: center; }
  h2 { margin: 0; font-size: var(--text-2xl); flex: 1; }
  p { font-size: var(--text-md); margin: 8px 0; }
  dl { margin: 0; display: grid; gap: 2px; }
  dt { margin-top: 8px; font-size: var(--text-md); }
  /* The gap is a margin so it does not depend on whitespace in the markup. */
  .alias { margin-left: 0.25em; white-space: nowrap; }
  dd { margin: 0; font-size: var(--text-md); }
</style>
