<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What /help shows: every slash command with its line of help (UI-07). -->
<script lang="ts">
  import { COMMANDS } from '../../lib/chat/commands';
  import { S } from '../../lib/ui/strings';
  import { closable } from '../../lib/ui/back.svelte';

  let { onclose }: { onclose: () => void } = $props();
</script>

<div class="modal" {@attach closable(onclose)} role="dialog" aria-modal="true" aria-labelledby="ch-title">
  <div class="dialog">
    <header>
      <h2 id="ch-title">Slash commands</h2>
      <button class="icon" aria-label="Close" onclick={onclose}>✕</button>
    </header>
    <p class="muted">Type a command in the message box and send it. Each one does what the matching button does. Several can run in a row: put each on its own line, or a | between them.</p>
    <dl>
      {#each COMMANDS as c (c.name)}
        <dt>
          <code>{c.usage}</code>
          {#each c.aliases as a (a)}{' '}<span class="alias"><span class="muted">{S.help.or}</span> <code>/{a}</code></span>{/each}
        </dt>
        <dd>{c.help}</dd>
      {/each}
    </dl>
    <p class="muted">These are RustyTavern's own commands. SillyTavern scripts (STscript) that need variables, macros or other commands are kept when imported, but do not run.</p>
  </div>
</div>

<style>
  .modal { position: fixed; inset: 0; background: rgb(0 0 0 / 0.6); display: grid; place-items: center; z-index: 30; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(560px, 100%); max-height: 90%; overflow-y: auto; }
  header { display: flex; align-items: center; }
  h2 { margin: 0; font-size: 18px; flex: 1; }
  p { font-size: 13px; margin: 8px 0; }
  dl { margin: 0; display: grid; gap: 2px; }
  dt { margin-top: 8px; font-size: 13px; }
  /* The gap is a margin so it does not depend on whitespace in the markup. */
  .alias { margin-left: 0.25em; white-space: nowrap; }
  dd { margin: 0; font-size: 13px; }
</style>
