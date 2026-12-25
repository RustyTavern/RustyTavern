<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Theme, fonts and custom CSS (UI-04). The theme and the CSS belong to the
     account, each its own settings key; fonts and sizes to this device. -->
<script lang="ts">
  import { guardKey } from '../../lib/settings/place';
  import { onMount } from 'svelte';
  import type { ImportTheme, ThemeImported } from '../../lib/api/types';
  import { http, newOpId } from '../../lib/api/http';
  import { app, errText } from '../../lib/app.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { GENERIC, PARTS, SIZES, isGeneric, type Part } from '../../lib/theme/fonts';
  import { DIALOGUE_KEY, dialogue } from '../../lib/theme/dialogue.svelte';
  import { customCssOff, fontSettings } from '../../lib/theme/look.svelte';
  import { CSS_KEY, THEME_KEY, chosen, themesOf } from '../../lib/theme/themes';
  import ExpandBox from '../ui/ExpandBox.svelte';
  import RangeField from '../ui/RangeField.svelte';
  import Select from '../ui/Select.svelte';

  const own = $derived(themesOf(app.userSettings));
  const current = $derived(chosen(app.userSettings));
  const themes = $derived([
    { key: 'dark', name: t('settings.appearance.theme.dark') },
    { key: 'light', name: t('settings.appearance.theme.light') },
    ...own,
  ]);

  let busy = $state(false);
  let imported = $state<ThemeImported | null>(null);

  async function importFile(e: Event & { currentTarget: HTMLInputElement }) {
    const input = e.currentTarget;
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    busy = true;
    imported = null;
    try {
      let theme: unknown;
      try {
        theme = JSON.parse(await file.text());
      } catch {
        throw new Error(t('settings.appearance.theme.notJson', { file: file.name }));
      }
      const body: ImportTheme = { op_id: newOpId(), theme, name: file.name.replace(/\.json$/i, '') };
      const r = await http.post<ThemeImported>('/api/themes/import', body);
      await app.loadSettings();
      await app.setUserSetting(THEME_KEY, r.key);
      imported = r;
    } catch (err) {
      app.toast(errText(err), 'error');
    } finally {
      busy = false;
    }
  }

  async function remove(key: string, name: string) {
    const value = $state.snapshot(app.userSettings[key]?.value);
    if (!(await app.setUserSetting(key, null))) return;
    if (imported?.key === key) imported = null;
    app.toast(t('settings.appearance.theme.deleted', { name }), 'info', {
      label: t('common.action.undo'),
      run: () => void app.setUserSetting(key, value),
    });
  }

  const OTHER = 'other';
  const PART_LABEL = {
    chat: 'settings.appearance.fonts.chat',
    interface: 'settings.appearance.fonts.interface',
    code: 'settings.appearance.fonts.code',
  } as const;
  const families = $derived([
    { value: '', label: t('settings.appearance.fonts.normal') },
    { value: 'sans' satisfies keyof typeof GENERIC, label: t('settings.appearance.fonts.sans') },
    { value: 'serif' satisfies keyof typeof GENERIC, label: t('settings.appearance.fonts.serif') },
    { value: 'mono' satisfies keyof typeof GENERIC, label: t('settings.appearance.fonts.mono') },
    { value: OTHER, label: t('settings.appearance.fonts.another') },
  ]);
  const rows = $derived(PARTS.map((part) => ({ part, f: fontSettings.fonts[part] })));
  /** Parts where "Another font" was picked and no name is typed yet. */
  let typing = $state<Record<Part, boolean>>({ chat: false, interface: false, code: false });

  function named(part: Part): boolean {
    const f = fontSettings.fonts[part].family;
    return typing[part] || (!!f && !isGeneric(f));
  }

  function pickFamily(part: Part, v: string) {
    typing[part] = v === OTHER;
    fontSettings.setFamily(part, v === OTHER ? '' : v);
  }

  function reset(part: Part) {
    typing[part] = false;
    fontSettings.setFamily(part, '');
    fontSettings.setSize(part, null);
  }

  const savedCss = $derived(String(app.userSettings[CSS_KEY]?.value ?? ''));
  /** Unsaved CSS, and the revision it was started from: null when there is none. */
  let draft = $state<{ css: string; rev: number } | null>(null);
  const dirty = $derived(draft !== null && draft.css !== savedCss);

  /** The save was refused because the CSS changed in another tab. */
  let stale = $state(false);

  function editCss(css: string) {
    draft = { css, rev: draft?.rev ?? app.userSettings[CSS_KEY]?.rev ?? 0 };
  }

  function discardCss() {
    draft = null;
    stale = false;
  }

  async function saveCss(): Promise<boolean> {
    if (!draft) return true;
    const { css, rev } = draft;
    if (await app.setUserSetting(CSS_KEY, css.trim() ? css : null, rev)) {
      // Keep what was typed while the save was on its way.
      stale = false;
      draft = draft && draft.css !== css ? { css: draft.css, rev: app.userSettings[CSS_KEY]?.rev ?? 0 } : null;
      return draft === null;
    }
    // Changed elsewhere: the text stays, and saving again replaces the other one.
    const now = app.userSettings[CSS_KEY]?.rev ?? 0;
    stale = now !== rev;
    if (draft) draft.rev = now;
    return false;
  }

  onMount(() =>
    app.guards.add(guardKey('appearance'), {
      dirty: () => dirty,
      save: saveCss,
      discard: discardCss,
      what: () => t('settings.appearance.css.title'),
    }),
  );
</script>

<div class="appearance">
  <h1>{t('settings.index.page.appearance')}</h1>

  <section data-setting="ui.theme">
    <h2>{t('settings.appearance.theme.title')}</h2>
    <p class="muted small">{t('settings.appearance.theme.about')}</p>
    <div class="themes" role="radiogroup" aria-label={t('settings.appearance.theme.title')}>
      {#each themes as th, i (th.key)}
        <div class="theme">
          <label class="opt"><input type="radio" name="theme" value={th.key} checked={current === th.key} onchange={() => app.setUserSetting(THEME_KEY, th.key)} /> <span class="name">{th.name}</span></label>
          {#if i > 1}<button class="danger" aria-label={t('settings.appearance.theme.deleteNamed', { name: th.name })} onclick={() => remove(th.key, th.name)}>{t('common.action.delete')}</button>{/if}
        </div>
      {/each}
    </div>
    {#if app.stEnabled}
      <label class="file" data-setting="theme.import">
        <input type="file" accept=".json,application/json" disabled={busy} onchange={importFile} />
        <span>{t('settings.appearance.theme.importFile')}</span>
      </label>
    {/if}
    {#if imported}
      <div class="report" role="status">
        <p>{t('settings.appearance.theme.imported', { name: imported.name, count: imported.used.length })}</p>
        {#if imported.ignored.length}
          <p class="small">{t('settings.appearance.theme.ignored', { count: imported.ignored.length })}</p>
          <ul class="small" data-testid="theme-ignored">
            {#each imported.ignored as f (f)}<li><code>{f}</code></li>{/each}
          </ul>
        {/if}
      </div>
    {/if}
  </section>

  <section data-setting="ui.dialogue_colors">
    <h2>{t('settings.appearance.dialogue.title')}</h2>
    <label class="opt"><input type="checkbox" checked={dialogue.on} onchange={(e) => app.setUserSetting(DIALOGUE_KEY, e.currentTarget.checked)} /> <span>{t('settings.appearance.dialogue.on')}</span></label>
    <p class="muted small">{t('settings.appearance.dialogue.about')}</p>
  </section>

  <section>
    <h2>{t('settings.appearance.fonts.title')}</h2>
    <p class="muted small">{t('settings.appearance.fonts.about')}</p>
    {#each rows as { part, f } (part)}
      <fieldset data-setting={`font.${part}`}>
        <legend>{t(PART_LABEL[part])}</legend>
        <div class="row">
          <Select label={t('settings.appearance.fonts.family')} options={families} value={named(part) ? OTHER : f.family} onchange={(v) => pickFamily(part, v)} testid={`font-${part}`} />
          {#if named(part)}
            <input type="text" aria-label={t('settings.appearance.fonts.name')} placeholder={t('settings.appearance.fonts.namePlaceholder')} autocomplete="off" spellcheck="false" value={f.family} oninput={(e) => ((typing[part] = true), fontSettings.setFamily(part, e.currentTarget.value))} />
          {/if}
          {#if f.family || f.size !== null}<button onclick={() => reset(part)}>{t('settings.appearance.fonts.reset')}</button>{/if}
        </div>
        <RangeField label={t('settings.appearance.fonts.size')} value={f.size ?? SIZES[part].normal} min={SIZES[part].min} max={SIZES[part].max} unit="px" onchange={(v) => fontSettings.setSize(part, v)} />
      </fieldset>
    {/each}
  </section>

  <section data-setting="ui.custom_css">
    <h2>{t('settings.appearance.css.title')}</h2>
    <p class="muted small">{t('settings.appearance.css.about')}</p>
    {#if app.safeMode?.active}
      <p class="note">{t('settings.appearance.css.safeMode')}</p>
    {:else if customCssOff}
      <p class="note">{t('settings.appearance.css.offHere')}</p>
    {/if}
    <ExpandBox label={t('settings.appearance.css.title')}>
      <textarea rows="8" aria-label={t('settings.appearance.css.title')} spellcheck="false" autocapitalize="none" autocomplete="off" value={draft?.css ?? savedCss} oninput={(e) => editCss(e.currentTarget.value)}></textarea>
    </ExpandBox>
    {#if stale}<p class="error small" role="alert">{t('settings.appearance.css.stale')}</p>{/if}
    <div class="row end">
      {#if dirty}<button onclick={discardCss}>{t('settings.appearance.css.discard')}</button>{/if}
      <button class="primary" disabled={!dirty} onclick={saveCss}>{t('common.action.save')}</button>
    </div>
  </section>
</div>

<style>
  .appearance { display: grid; gap: 20px; max-width: 640px; padding: 16px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: var(--text-4xl); }
  h2 { margin: 0; font-size: var(--text-base); }
  p { margin: 0; }
  section { display: grid; gap: 8px; min-width: 0; }
  .small { font-size: var(--text-sm); }
  .themes { display: grid; gap: 4px; }
  .theme { display: flex; gap: 8px; align-items: center; justify-content: space-between; }
  .opt { display: flex; gap: 8px; align-items: center; min-height: 34px; flex: 1; min-width: 0; }
  .name { overflow-wrap: anywhere; min-width: 0; }
  .report, .note { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius-md); padding: 8px 10px; display: grid; gap: 6px; }
  .report ul { list-style: none; margin: 0; padding: 0; display: flex; flex-wrap: wrap; gap: 4px 10px; max-height: 160px; overflow-y: auto; }
  .report code { font-family: var(--mono); overflow-wrap: anywhere; }
  fieldset { border: 1px solid var(--border); border-radius: var(--radius-md); display: grid; gap: 8px; padding: 8px 10px; margin: 0; min-width: 0; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  .row input { flex: 1; min-width: 160px; }
  .end { justify-content: flex-end; }
  textarea { width: 100%; resize: vertical; font-family: var(--mono); font-size: var(--code-box-size); }
  .file { position: relative; display: inline-flex; justify-self: start; }
  .file input { position: absolute; inset: 0; opacity: 0; cursor: pointer; }
  .file span { border: 1px solid var(--border); border-radius: var(--radius-md); padding: 6px 12px; min-height: 34px; display: inline-flex; align-items: center; background: var(--panel-2); }
  .file:focus-within span { border-color: var(--accent-2); }
</style>
