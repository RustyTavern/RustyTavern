<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import CardFolderSection from './CardFolderSection.svelte';
  import JsonlSection from './JsonlSection.svelte';
  import SnapshotsSection from './SnapshotsSection.svelte';
  import ServerSection from './ServerSection.svelte';
  import WindowSection from './WindowSection.svelte';
  import { showsRemote, windowEngine } from '../../lib/settings/window';
  import { ST_KEY, app } from '../../lib/app.svelte';
  import { unread } from '../../lib/chat/unread.svelte';
  import { around, t } from '../../lib/i18n/index.svelte';

  import { onMount } from 'svelte';
  import { http } from '../../lib/api/http';
  import type { Extension, TabTarget } from '../../lib/api/types';

  /** Updates waiting for an admin; checks only record them, so this is where they are noticed. */
  let extensionUpdates = $state(0);
  async function countUpdates() {
    if (!app.me?.admin) return;
    // Only a hint: the Extensions page says what went wrong.
    const all = await http.get<Extension[]>('/api/extensions').catch(() => []);
    extensionUpdates = all.filter((e) => e.source?.update).length;
  }
  onMount(() => {
    void countUpdates();
    return app.onAnyEvent((e) => e.kind === 'extension' && void countUpdates());
  });

  /** Settings pages open beside this one; Ctrl+click or middle-click opens a tab. */
  function beside(kind: TabTarget['kind']) {
    const target = { kind } as TabTarget;
    return {
      onclick: (e: MouseEvent) => void app.openSettingsPage(target, e),
      onauxclick: (e: MouseEvent) => {
        if (e.button === 1) void app.openSettingsPage(target, e);
      },
    };
  }

  let notifyNote = $state('');
  async function toggleNotify(on: boolean) {
    const now = await unread.setNotify(on);
    notifyNote = on && !now ? t('settings.page.replies.refused') : '';
  }

  const outsideModes = $derived([
    ['smart', t('settings.page.display.outside.smart')],
    ['always', t('settings.page.display.outside.always')],
    ['never', t('settings.page.display.outside.never')],
  ] as const);
  const emptyBox = $derived(around('settings.page.keys.inEmptyBox', 'keys', { keys: '' }));
  const inEditor = $derived(around('settings.page.keys.inEditor', 'keys', { keys: '' }));
  const checkEvery = $derived(around('settings.page.library.checkEvery', 'input', { input: '' }));
  const signedIn = $derived(
    app.me?.admin
      ? around('settings.page.account.signedInAdmin', 'handle', { handle: '' })
      : around('settings.page.account.signedIn', 'handle', { handle: '' }),
  );
</script>

<div class="settings">
  <h1>{t('settings.page.title')}</h1>

  <section>
    <h2>{t('settings.page.tabs.title')}</h2>
    <p class="muted">{t('settings.page.tabs.about')}</p>
    <label class="opt"><input type="radio" name="tabmode" checked={app.tabMode === 'in_app'} onchange={() => app.setUserSetting('ui.tab_mode', 'in_app')} /> {t('settings.page.tabs.inApp')}</label>
    <label class="opt"><input type="radio" name="tabmode" checked={app.tabMode === 'browser'} onchange={() => app.setUserSetting('ui.tab_mode', 'browser')} /> {t('settings.page.tabs.browser')}</label>
  </section>

  <section>
    <h2>{t('settings.page.display.title')}</h2>
    <p class="muted">{t('settings.page.display.about')}</p>
    <div class="row"><button {...beside('appearance')}>{t('settings.page.display.open')}</button></div>
    <fieldset class="outside">
      <legend>{t('settings.page.display.outside.title')}</legend>
      {#each outsideModes as [m, label] (m)}
        <label class="opt"><input type="radio" name="outside" checked={app.dialogClickOutside === m} onchange={() => app.setUserSetting('ui.dialog_click_outside', m)} /> {label}</label>
      {/each}
    </fieldset>
  </section>

  {#if windowEngine || showsRemote}<ServerSection />{/if}
  {#if windowEngine && app.me?.admin}<WindowSection drawn={windowEngine} />{/if}

  <section>
    <h2>{t('settings.page.replies.title')}</h2>
    <p class="muted">{t('settings.page.replies.about')}</p>
    {#if unread.notifySupported}
      <label class="opt">
        <input type="checkbox" checked={unread.notify} disabled={unread.notifyBlocked && !unread.notify} onchange={(e) => toggleNotify(e.currentTarget.checked)} />
        {t('settings.page.replies.notify')}
      </label>
      {#if unread.notifyBlocked}<p class="muted small">{t('settings.page.replies.blocked')}</p>{/if}
      {#if notifyNote}<p class="error small">{notifyNote}</p>{/if}
    {/if}
  </section>

  <section>
    <h2>{t('settings.page.keys.title')}</h2>
    <p class="muted">{t('settings.page.keys.back')}</p>
    <dl class="keys">
      <dt><kbd>Esc</kbd></dt><dd>{t('settings.page.keys.escape')}</dd>
      <dt><kbd>Enter</kbd> / <kbd>Shift</kbd>+<kbd>Enter</kbd></dt><dd>{t('settings.page.keys.enter')}</dd>
      <dt>{emptyBox[0]}<kbd>↑</kbd>{emptyBox[1]}</dt><dd>{t('settings.page.keys.editLast')}</dd>
      <dt>{emptyBox[0]}<kbd>←</kbd> <kbd>→</kbd>{emptyBox[1]}</dt><dd>{t('terms.swipe.keyHelp')}</dd>
      <dt><kbd>Alt</kbd>+<kbd>1</kbd>…<kbd>9</kbd></dt><dd>{t('settings.page.keys.tabs')}</dd>
      <dt><kbd>Ctrl</kbd>+<kbd>W</kbd></dt><dd>{t('settings.page.keys.closeTab')}</dd>
      <dt><kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>W</kbd></dt><dd>{t('settings.page.keys.closeAll')}</dd>
      <dt><kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd></dt><dd>{t('settings.page.keys.stepTabs')}</dd>
      <dt><kbd>/</kbd></dt><dd>{t('settings.page.keys.search')}</dd>
      <dt>{inEditor[0]}<kbd>Ctrl</kbd>+<kbd>S</kbd>{inEditor[1]}</dt><dd>{t('settings.page.keys.save')}</dd>
    </dl>
  </section>

  <section>
    <h2>{t('settings.page.connections.title')}</h2>
    <p class="muted">{t('settings.page.connections.about')}</p>
    <div class="row">
      <button {...beside('connections')}>{t('settings.page.connections.open')}</button>
      <button {...beside('endpoints')}>{t('settings.page.connections.endpoints')}</button>
    </div>
  </section>

  <section>
    <h2>{t('settings.page.writing.title')}</h2>
    <p class="muted">{t('settings.page.writing.about')}</p>
    <div class="row">
      <button {...beside('generation')}>{t('settings.page.writing.generation')}</button>
      <button {...beside('presets')}>{t('settings.page.writing.presets')}</button>
      <button {...beside('prompt_format')}>{t('settings.page.writing.promptFormat')}</button>
      <button {...beside('world_info')}>{t('settings.page.writing.worldInfo')}</button>
      <button {...beside('memory')}>{t('settings.page.writing.memory')}</button>
      <button {...beside('summaries')}>{t('settings.page.writing.summaries')}</button>
      <button {...beside('personas')}>{t('settings.page.writing.personas')}</button>
      <button {...beside('regex')}>{t('settings.page.writing.regex')}</button>
      <button {...beside('tools')}>{t('settings.page.writing.tools')}</button>
    </div>
  </section>

  <section>
    <h2>{t('settings.page.search.title')}</h2>
    <label class="opt">
      <input type="checkbox" checked={app.userSettings['search.meaning']?.value === true} onchange={(e) => app.setUserSetting('search.meaning', e.currentTarget.checked)} />
      {t('settings.page.search.meaning')}
    </label>
    <p class="muted">{t('settings.page.search.about')}</p>
    <div class="row"><button {...beside('search')}>{t('settings.page.search.open')}</button><span class="muted">{t('settings.page.search.progress')}</span></div>
  </section>

  <section>
    <h2>{t('settings.page.library.title')}</h2>
    <label class="opt">
      <input type="checkbox" checked={app.userSettings['library.follow_latest']?.value === true} onchange={(e) => app.setUserSetting('library.follow_latest', e.currentTarget.checked)} />
      {t('settings.page.library.followLatest')}
    </label>
    <p class="muted">{t('settings.page.library.followAbout')}</p>
    <label class="opt">
      {checkEvery[0]}
      <input
        type="number"
        min="1"
        step="1"
        style="width: 64px"
        value={Number(app.userSettings['library.check_interval_days']?.value ?? 7) || 7}
        onchange={(e) => {
          const v = Math.round(Number(e.currentTarget.value));
          if (Number.isFinite(v) && v >= 1) void app.setUserSetting('library.check_interval_days', v);
        }}
      />
      {checkEvery[1]}
    </label>
    <p class="muted">{t('settings.page.library.checkAbout')}</p>
    <div class="row"><button {...beside('cleanup')}>{t('settings.page.library.cleanup')}</button></div>
    <p class="muted">{t('settings.page.library.cleanupAbout')}</p>
  </section>

  <section>
    <h2>{t('extensions.title')}</h2>
    <p class="muted">{t('extensions.about')}</p>
    <div class="row"><button {...beside('extensions')}>{t('extensions.open')}</button>{#if extensionUpdates}<span>{t('extensions.source.waiting', { count: extensionUpdates })}</span>{/if}</div>
  </section>

  <CardFolderSection />

  <section>
    <h2>{t('settings.page.sillytavern.title')}</h2>
    <label class="opt">
      <input type="checkbox" data-testid="st-switch" checked={app.stEnabled} onchange={(e) => app.setUserSetting(ST_KEY, e.currentTarget.checked ? null : false)} />
      {t('settings.page.sillytavern.toggle')}
    </label>
    <p class="muted">{t('settings.page.sillytavern.about')}</p>
  </section>

  {#if app.stEnabled}<JsonlSection />{/if}

  <section>
    <h2>{t('settings.page.copy.title')}</h2>
    <p class="muted">{t('settings.page.copy.about')}</p>
    <div class="row"><button {...beside('copy')}>{t('settings.page.copy.open')}</button></div>
  </section>

  <SnapshotsSection />

  {#if app.me?.admin}
    <section>
      <h2>{t('settings.page.server.title')}</h2>
      <div class="row"><button {...beside('admin')}>{t('settings.page.server.admin')}</button></div>
      <p class="muted">{t('settings.page.server.about')}</p>
    </section>
  {/if}

  <section>
    <h2>{t('settings.page.account.title')}</h2>
    <p>{signedIn[0]}<b>{app.me?.handle}</b>{signedIn[1]}</p>
    <div class="row">
      <button {...beside('devices')}>{t('settings.page.account.devices')}</button>
      <button onclick={() => app.logout()}>{t('settings.page.account.logOut')}</button>
    </div>
    <p class="muted">{t('settings.page.account.about')}</p>
  </section>
</div>

<style>
  .settings { padding: 16px; max-width: 640px; display: grid; gap: 18px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: var(--text-4xl); }
  h2 { margin: 0 0 6px; font-size: var(--text-base); }
  section { display: grid; gap: 6px; }
  p { margin: 0; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  .keys { display: grid; grid-template-columns: max-content 1fr; gap: 4px 12px; margin: 0; font-size: var(--text-md); }
  .keys dd { margin: 0; color: var(--muted); }
  kbd { font: inherit; font-size: var(--text-sm); padding: 0 5px; border: 1px solid var(--border); border-radius: var(--radius-xs); background: var(--bg-2); }
  .small { font-size: var(--text-sm); }
  fieldset.outside { border: none; padding: 0; margin: 8px 0 0; }
  .opt { display: flex; gap: 8px; align-items: center; min-height: 32px; }
</style>
