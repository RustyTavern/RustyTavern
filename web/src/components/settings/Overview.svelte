<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What Settings opens on: the connection, preset and persona for all chats,
     and where there is room, every setting that differs from its default. -->
<script lang="ts">
  import { onDestroy, tick } from 'svelte';
  import Select from '../ui/Select.svelte';
  import SettingRow from '../ui/SettingRow.svelte';
  import { app } from '../../lib/app.svelte';
  import { unread } from '../../lib/chat/unread.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { resetSetting } from '../../lib/settings/changed.svelte';
  import { InUseNow } from '../../lib/settings/inUse.svelte';
  import { opens } from '../../lib/settings/opens';
  import { changedSettings, PAGES, type Change, type Viewer } from '../../lib/settings/pages';
  import { fontSettings } from '../../lib/theme/look.svelte';

  /** Without `viewer`, only what is in use. */
  let { viewer }: { viewer?: Viewer } = $props();

  const now = new InUseNow();
  onDestroy(now.start());

  const lists = $derived(now.lists);
  /** Shown while nothing that can be picked is in use. */
  const none = $derived({ value: '', label: t('settings.overview.pick'), disabled: true });
  const presets = $derived(
    [...(lists?.presets ?? [])].sort((a, b) => a.section.localeCompare(b.section)).map((p) => ({ value: String(p.id), label: p.name, group: p.section || undefined })),
  );

  const changed = $derived(
    viewer ? changedSettings(viewer, { entries: app.userSettings, connections: lists?.connections ?? null, fonts: fontSettings.fonts, notify: unread.notify }) : [],
  );

  let heading = $state<HTMLElement>();
  let list = $state<HTMLUListElement>();
  let busy = $state(false);

  async function reset(c: Change, at: number) {
    if (busy) return;
    busy = true;
    try {
      if (!(await resetSetting(c))) return;
    } finally {
      busy = false;
    }
    await tick();
    // Its button went away with the row.
    if (document.activeElement !== document.body) return;
    const left = list?.querySelectorAll<HTMLElement>('.reset') ?? [];
    (left[Math.min(at, left.length - 1)] ?? heading)?.focus();
  }
</script>

<section aria-labelledby="in-use-now">
  <h2 id="in-use-now">{t('settings.overview.inUse')}</h2>
  <p class="muted small">{t('settings.overview.inUseAbout')}</p>
  {#if now.failed}
    <p class="failed error">{t('settings.overview.listsFailed')} <button onclick={() => now.load()}>{t('common.action.retry')}</button></p>
  {/if}
  {#if lists && app.settingsLoaded}
    <SettingRow
      setting="in_use.connection"
      name={t('settings.overview.connection')}
      help={lists.connections.length ? undefined : t('settings.overview.noConnection')}
      note={lists.connections.length && !now.connection ? t('settings.overview.connectionGone') : undefined}
      named
    >
      {#snippet field({ describedby })}
        {#if lists.connections.length}
          <Select
            value={String(now.connection?.id ?? '')}
            label={t('settings.overview.connection')}
            {describedby}
            options={[...(now.connection ? [] : [none]), ...lists.connections.map((c) => ({ value: String(c.id), label: c.name }))]}
            onchange={(v) => void app.setUserSetting('connection', Number(v))}
          />
        {:else}
          <button class="primary" aria-describedby={describedby} onclick={(e) => void app.openSettingsPage('connections', e, 'connections.service')}>{t('settings.overview.addConnection')}</button>
        {/if}
      {/snippet}
    </SettingRow>
    <SettingRow
      setting="in_use.preset"
      name={t('settings.overview.preset')}
      note={now.closerPreset && now.connection ? t('settings.generation.usesInstead', { name: now.connection.name, value: now.closerPreset.name }) : undefined}
      named
    >
      {#snippet field({ describedby })}
        <Select
          value={String(now.preset?.id ?? '')}
          label={t('settings.overview.preset')}
          {describedby}
          options={[{ value: '', label: t('settings.overview.noPreset') }, ...presets]}
          onchange={(v) => void app.setUserSetting('preset', v === '' ? null : Number(v))}
        />
      {/snippet}
    </SettingRow>
    <SettingRow setting="in_use.persona" name={t('settings.overview.persona')} help={lists.personas.length ? undefined : t('settings.overview.noPersona')} named>
      {#snippet field({ describedby })}
        {#if lists.personas.length}
          <Select
            value={String(now.persona?.id ?? '')}
            label={t('settings.overview.persona')}
            {describedby}
            options={[...(now.persona ? [] : [none]), ...lists.personas.map((p) => ({ value: String(p.id), label: p.name }))]}
            onchange={(v) => void now.pickPersona(Number(v))}
          />
        {:else}
          <button aria-describedby={describedby} onclick={(e) => void app.openSettingsPage('personas', e, 'personas.add')}>{t('settings.overview.addPersona')}</button>
        {/if}
      {/snippet}
    </SettingRow>
  {:else if !now.failed}
    <p class="muted">{t('common.state.loading')}</p>
  {/if}
</section>

{#if viewer && app.settingsLoaded}
  <section aria-labelledby="changed-by-you">
    <h2 id="changed-by-you" tabindex="-1" bind:this={heading}>{t('settings.overview.changed', { count: changed.length })}</h2>
    {#if changed.length}
      <ul bind:this={list}>
        {#each changed as c, i (c.setting.id)}
          {const name = $derived(c.setting.name())}
          <li data-changed={c.setting.id}>
            <button class="go" {...opens(c.page, c.setting.id)}>
              <span>{t('settings.overview.value', { name, value: c.value })}</span>
              <span class="muted small">{PAGES[c.page].title()}</span>
            </button>
            <button class="reset" aria-label={t('settings.row.resetNamed', { name })} onclick={() => void reset(c, i)}>{t('settings.row.reset')}</button>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="muted">{t('settings.overview.nothing')}</p>
    {/if}
  </section>
{/if}

<style>
  section { min-width: 0; padding: 0 16px 4px; background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); }
  h2 { margin: 0; padding: 12px 0 4px; font-size: var(--text-base); font-weight: 600; color: var(--text); }
  h2:focus { outline: none; }
  p { margin: 0; padding-bottom: 8px; }
  section :global(.setting + .setting), li { border-top: 1px solid var(--border); }
  section :global(.control .select) { width: 260px; max-width: 100%; }
  ul { list-style: none; margin: 0; padding: 0; }
  li { display: flex; align-items: center; gap: 16px; padding: 6px 0; }
  .go { flex: 1; min-width: 0; display: grid; gap: 2px; padding: 4px 0; text-align: left; border: 0; background: none; overflow-wrap: anywhere; }
  .go:hover { color: var(--accent); }
  .reset { flex: none; }
  .small { font-size: var(--text-sm); }
  .failed { padding-top: 8px; }
</style>
