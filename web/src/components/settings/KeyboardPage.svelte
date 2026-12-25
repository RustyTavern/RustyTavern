<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The keys the app knows, and what back does on a phone. -->
<script lang="ts">
  import PageFrame from './PageFrame.svelte';
  import { around, t } from '../../lib/i18n/index.svelte';

  const emptyBox = $derived(around('settings.page.keys.inEmptyBox', 'keys', { keys: '' }));
  const inEditor = $derived(around('settings.page.keys.inEditor', 'keys', { keys: '' }));
</script>

<PageFrame title={t('settings.index.page.keyboard')}>
  <section data-setting="keys.back">
    <h2>{t('settings.page.keys.title')}</h2>
    <p class="muted">{t('settings.page.keys.back')}</p>
    <dl class="keys">
      <dt><kbd>Esc</kbd></dt><dd data-setting="keys.escape">{t('settings.page.keys.escape')}</dd>
      <dt><kbd>Enter</kbd> / <kbd>Shift</kbd>+<kbd>Enter</kbd></dt><dd data-setting="keys.enter">{t('settings.page.keys.enter')}</dd>
      <dt>{emptyBox[0]}<kbd>↑</kbd>{emptyBox[1]}</dt><dd data-setting="keys.edit_last">{t('settings.page.keys.editLast')}</dd>
      <dt>{emptyBox[0]}<kbd>←</kbd> <kbd>→</kbd>{emptyBox[1]}</dt><dd data-setting="keys.swipe">{t('terms.swipe.keyHelp')}</dd>
      <dt><kbd>Alt</kbd>+<kbd>1</kbd>…<kbd>9</kbd></dt><dd data-setting="keys.tabs">{t('settings.page.keys.tabs')}</dd>
      <dt><kbd>Ctrl</kbd>+<kbd>W</kbd></dt><dd data-setting="keys.close_tab">{t('settings.page.keys.closeTab')}</dd>
      <dt><kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>W</kbd></dt><dd data-setting="keys.close_all">{t('settings.page.keys.closeAll')}</dd>
      <dt><kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd></dt><dd data-setting="keys.step_tabs">{t('settings.page.keys.stepTabs')}</dd>
      <dt><kbd>/</kbd></dt><dd data-setting="keys.search">{t('settings.page.keys.search')}</dd>
      <dt>{inEditor[0]}<kbd>Ctrl</kbd>+<kbd>S</kbd>{inEditor[1]}</dt><dd data-setting="keys.save">{t('settings.page.keys.save')}</dd>
    </dl>
  </section>
</PageFrame>

<style>
  .keys { display: grid; grid-template-columns: max-content 1fr; gap: 4px 12px; margin: 0; font-size: var(--text-md); }
  .keys dd { margin: 0; color: var(--muted); }
  kbd { font: inherit; font-size: var(--text-sm); padding: 0 5px; border: 1px solid var(--border); border-radius: var(--radius-xs); background: var(--bg-2); }
</style>
