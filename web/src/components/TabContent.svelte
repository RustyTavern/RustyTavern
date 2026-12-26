<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { t } from '../lib/i18n/index.svelte';
  import type { TabTarget } from '../lib/api/types';
  import { pageOfTab } from '../lib/settings/pages';
  import { loadView } from './settings/views';

  let { target, active }: { target: TabTarget; active: boolean } = $props();

  // The shell paints first; the chat view (and the markdown parser it
  // needs) and the other pages load their code when first shown (UI-13).
  const chatId = $derived(target.kind === 'chat' ? target.id : 0);
  const chatView = $derived(target.kind === 'chat' ? import('./chat/ChatView.svelte') : null);
  const editor = $derived(target.kind === 'character' ? import('./library/CharacterEditor.svelte') : null);
  const libraryPage = $derived(target.kind === 'library' ? import('./pages/LibraryPage.svelte') : null);
  const creatorPage = $derived(target.kind === 'creator' ? import('./pages/CreatorPage.svelte') : null);
  const settingsPage = $derived(pageOfTab(target));
  const searchPage = $derived(target.kind === 'search' ? import('./pages/SearchPage.svelte') : settingsPage ? loadView(settingsPage).then((view) => ({ default: view })) : null);
  const settings = $derived(target.kind === 'settings' ? import('./pages/SettingsPage.svelte') : null);
  const panel = $derived(target.kind === 'extension' ? import('./ext/PanelPage.svelte') : null);
  const page = $derived.by(() => {
    switch (target.kind) {
      case 'trash':
        return import('./pages/TrashPage.svelte');
      case 'inbox':
        return import('./library/InboxPage.svelte');
      case 'link_library':
        return import('./library/LinkLibraryPage.svelte');
      case 'queue':
        return import('./chat/QueuePage.svelte');
      case 'tags':
        return import('./library/TagsPage.svelte');
      default:
        return null;
    }
  });
</script>

{#if chatView && target.kind === 'chat'}
  {#await chatView}
    <p class="muted pad">{t('shell.tabs.loading')}</p>
  {:then m}
    <m.default id={chatId} {active} />
  {:catch}
    <p class="error pad">{t('shell.tabs.chatFailed')}</p>
  {/await}
{:else if editor && target.kind === 'character'}
  {#await editor}
    <p class="muted pad">{t('shell.tabs.loading')}</p>
  {:then m}
    <div class="page"><m.default id={target.id} {active} /></div>
  {:catch}
    <p class="error pad">{t('shell.tabs.pageFailed')}</p>
  {/await}
{:else if searchPage}
  {#await searchPage}
    <p class="muted pad">{t('shell.tabs.loading')}</p>
  {:then m}
    <div class="page"><m.default {active} /></div>
  {:catch}
    <p class="error pad">{t('shell.tabs.pageFailed')}</p>
  {/await}
{:else if settings}
  {#await settings}
    <p class="muted pad">{t('shell.tabs.loading')}</p>
  {:then m}
    <m.default {active} />
  {:catch}
    <p class="error pad">{t('shell.tabs.pageFailed')}</p>
  {/await}
{:else if libraryPage}
  {#await libraryPage}
    <p class="muted pad">{t('shell.tabs.loading')}</p>
  {:then m}
    <div class="page full"><m.default {active} /></div>
  {:catch}
    <p class="error pad">{t('shell.tabs.pageFailed')}</p>
  {/await}
{:else if panel && target.kind === 'extension'}
  {#await panel then m}
    <div class="page"><m.default extension={target.extension} panel={target.panel} /></div>
  {:catch}
    <p class="error pad">{t('shell.tabs.pageFailed')}</p>
  {/await}
{:else if creatorPage && target.kind === 'creator'}
  {#await creatorPage}
    <p class="muted pad">{t('shell.tabs.loading')}</p>
  {:then m}
    <div class="page full"><m.default name={target.name} {active} /></div>
  {:catch}
    <p class="error pad">{t('shell.tabs.pageFailed')}</p>
  {/await}
{:else if page}
  {#await page}
    <p class="muted pad">{t('shell.tabs.loading')}</p>
  {:then m}
    <div class="page"><m.default /></div>
  {:catch}
    <p class="error pad">{t('shell.tabs.pageFailed')}</p>
  {/await}
{:else}
  <p class="muted pad">{t('shell.tabs.comingLater')}</p>
{/if}

<style>
  .pad { padding: 16px; }
  .page { overflow-y: auto; height: 100%; }
  .page.full { overflow: hidden; }
</style>
