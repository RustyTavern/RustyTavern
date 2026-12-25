<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Asks what a new topic entry is about, before the model starts (MEM-06). -->
<script lang="ts">
  import { t } from '../../lib/i18n/index.svelte';
  import { lines } from '../../lib/memory/edit.svelte';

  interface Props {
    /** Has the model write it. True once it was asked. */
    onstart: (topic: string, keywords: string[]) => Promise<boolean>;
    onclose: () => void;
  }
  let { onstart, onclose }: Props = $props();

  let topic = $state('');
  let keywords = $state('');
  let busy = $state(false);

  async function start() {
    busy = true;
    if (await onstart(topic.trim(), lines(keywords))) onclose();
    busy = false;
  }
</script>

<form
  onsubmit={(e) => {
    e.preventDefault();
    void start();
  }}
>
  <p class="muted small">{t('memory.topic.about')}</p>
  <label class="field">
    <span>{t('memory.topic.name')}</span>
    <input type="text" maxlength="200" bind:value={topic} />
  </label>
  <label class="field">
    <span>{t('memory.edit.keywords')}</span>
    <textarea rows="2" bind:value={keywords}></textarea>
  </label>
  {#if topic.trim() && !keywords.trim()}<p class="muted small">{t('memory.mode.noKeywords')}</p>{/if}
  <div class="row">
    <button type="submit" class="primary" disabled={busy || !topic.trim()}>{t('memory.topic.start')}</button>
    <button type="button" disabled={busy} onclick={onclose}>{t('common.action.cancel')}</button>
  </div>
</form>

<style>
  form { display: grid; grid-template-columns: minmax(0, 1fr); gap: 8px; }
  p { margin: 0; }
  .small { font-size: var(--text-sm); }
  .field { display: grid; gap: 4px; }
  input, textarea { width: 100%; box-sizing: border-box; }
  textarea { resize: vertical; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
</style>
