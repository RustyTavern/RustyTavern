<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Samplers, reply length and presets (GEN-05, SYS-17). A preset is a
     named settings scope; the active one applies between the connection and
     the character, so a chat can still override a single value. -->
<script lang="ts">
  import ExpandBox from '../ui/ExpandBox.svelte';
  import { askConfirm, askText } from '../../lib/ui/dialog.svelte';
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import { ScopeSettings, num } from '../../lib/settings/scope.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import PresetPicker from '../ui/PresetPicker.svelte';

  interface Preset {
    id: number;
    kind: string;
    name: string;
    rev: number;
    section: string;
    data: unknown;
  }

  /** Neutral sampler names; the server maps them for each backend. */
  const SAMPLERS = [
    { key: 'temperature', label: 'settings.generation.sampler.temperature', hint: 'settings.generation.hint.temperature', step: 0.01 },
    { key: 'min_p', label: 'settings.generation.sampler.minP', hint: 'settings.generation.hint.minP', step: 0.01 },
    { key: 'top_p', label: 'settings.generation.sampler.topP', hint: 'settings.generation.hint.oneOff', step: 0.01 },
    { key: 'top_k', label: 'settings.generation.sampler.topK', hint: 'settings.generation.hint.zeroOff', step: 1 },
    { key: 'typical_p', label: 'settings.generation.sampler.typicalP', hint: 'settings.generation.hint.oneOff', step: 0.01 },
    { key: 'tfs', label: 'settings.generation.sampler.tfs', hint: 'settings.generation.hint.oneOff', step: 0.01 },
    { key: 'top_a', label: 'settings.generation.sampler.topA', hint: 'settings.generation.hint.zeroOff', step: 0.01 },
    { key: 'rep_pen', label: 'settings.generation.sampler.repPen', hint: 'settings.generation.hint.repPen', step: 0.01 },
    { key: 'rep_pen_range', label: 'settings.generation.sampler.repPenRange', hint: 'settings.generation.hint.repPenRange', step: 1 },
    { key: 'presence_penalty', label: 'settings.generation.sampler.presencePenalty', hint: null, step: 0.01 },
    { key: 'frequency_penalty', label: 'settings.generation.sampler.frequencyPenalty', hint: null, step: 0.01 },
    { key: 'dry_multiplier', label: 'settings.generation.sampler.dryMultiplier', hint: 'settings.generation.hint.dryMultiplier', step: 0.01 },
    { key: 'dry_base', label: 'settings.generation.sampler.dryBase', hint: null, step: 0.01 },
    { key: 'dry_allowed_length', label: 'settings.generation.sampler.dryAllowedLength', hint: null, step: 1 },
    { key: 'xtc_threshold', label: 'settings.generation.sampler.xtcThreshold', hint: null, step: 0.01 },
    { key: 'xtc_probability', label: 'settings.generation.sampler.xtcProbability', hint: 'settings.generation.hint.xtcProbability', step: 0.01 },
    { key: 'mirostat', label: 'settings.generation.sampler.mirostat', hint: 'settings.generation.hint.mirostat', step: 1 },
    { key: 'mirostat_tau', label: 'settings.generation.sampler.mirostatTau', hint: null, step: 0.01 },
    { key: 'mirostat_eta', label: 'settings.generation.sampler.mirostatEta', hint: null, step: 0.01 },
    { key: 'seed', label: 'settings.generation.sampler.seed', hint: 'settings.generation.hint.seed', step: 1 },
  ] as const;

  let presets = $state<Preset[]>([]);
  let editing = $state('user');
  const scope = new ScopeSettings('user');
  let newName = $state('');
  let error = $state('');

  const active = $derived(app.userSettings['preset']?.value as number | undefined);
  const ours = $derived(presets.filter((p) => p.kind === 'generation'));
  const imported = $derived(presets.filter((p) => p.kind === 'text_completion'));
  /** Older settings keep all samplers in one `samplers` object; new saves
   *  use one `sampler.<name>` key each, so two tabs never collide. */
  const legacy = $derived(scope.get<Record<string, number>>('samplers', {}));
  function sampler(key: string): number | '' {
    const v = scope.get<number | null>(`sampler.${key}`, null);
    return v ?? legacy[key] ?? '';
  }

  async function loadPresets() {
    try {
      presets = await http.get<Preset[]>('/api/presets');
    } catch (e) {
      error = errText(e);
    }
  }

  onMount(() => {
    loadPresets();
    scope.load('user');
    const stopSettings = scope.follow();
    const stopPresets = app.onAnyEvent((e) => {
      if (e.kind === 'preset') void loadPresets();
    });
    return () => {
      stopSettings();
      stopPresets();
    };
  });

  function edit(s: string) {
    editing = s;
    scope.load(s);
  }

  async function setSampler(key: string, raw: string) {
    if (!(await scope.set(`sampler.${key}`, num(raw)))) return;
    if (key in legacy) {
      const rest = { ...legacy };
      delete rest[key];
      await scope.set('samplers', Object.keys(rest).length ? rest : null);
    }
  }

  async function setNumber(key: string, raw: string) {
    await scope.set(key, num(raw));
  }

  async function create(copyFrom?: number) {
    const from = presets.find((p) => p.id === copyFrom);
    const name = newName.trim() || (copyFrom ? t('settings.generation.copyName', { name: from?.name ?? '' }) : t('settings.generation.newPreset'));
    try {
      const p = await http.post<Preset>('/api/presets', { op_id: newOpId(), name, copy_from: copyFrom });
      newName = '';
      await loadPresets();
      edit(`preset:${p.id}`);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function rename(p: Preset) {
    const name = await askText(t('settings.generation.renamePrompt'), { value: p.name });
    if (!name || name === p.name) return;
    try {
      await http.post(`/api/presets/${p.id}/rename`, { op_id: newOpId(), base_rev: p.rev, name });
      await loadPresets();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function adopt(p: Preset) {
    try {
      await http.post(`/api/presets/${p.id}/adopt`, { op_id: newOpId() });
      app.toast(t('settings.generation.adopted', { name: p.name }));
      edit(`preset:${p.id}`);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function remove(p: Preset) {
    if (!await askConfirm(t('settings.generation.trashConfirm', { name: p.name }))) return;
    try {
      await http.post('/api/trash/delete', { op_id: newOpId(), kind: 'preset', id: p.id, base_rev: p.rev });
      if (active === p.id) await app.setUserSetting('preset', null);
      if (editing === `preset:${p.id}`) edit('user');
      await loadPresets();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  function label(s: string): string {
    if (s === 'user') return t('settings.generation.yourDefaults');
    const id = Number(s.split(':')[1]);
    return presets.find((p) => p.id === id)?.name ?? s;
  }
</script>

<div class="gen">
  <h1>{t('settings.generation.title')}</h1>
  <p class="muted">{t('settings.generation.intro')}</p>
  {#if error}<p class="error">{error}</p>{/if}

  <section>
    <h2>{t('settings.generation.activeTitle')}</h2>
    <PresetPicker presets={[...ours, ...imported]} value={active ?? null} none noneLabel={t('settings.generation.none')} label={t('settings.generation.activeTitle')} onpick={(id) => app.setUserSetting('preset', id)} />
  </section>

  <section>
    <h2>{t('settings.generation.presetsTitle')}</h2>
    <ul>
      <li class={{ on: editing === 'user' }}>
        <button class="link" onclick={() => edit('user')}>{t('settings.generation.yourDefaults')}</button>
      </li>
      {#each ours as p (p.id)}
        <li class={{ on: editing === `preset:${p.id}` }}>
          <button class="link" onclick={() => edit(`preset:${p.id}`)}>{p.name}</button>
          {#if active === p.id}<span class="tag">{t('settings.generation.active')}</span>{/if}
          <span class="grow"></span>
          <button onclick={() => create(p.id)}>{t('settings.generation.copy')}</button>
          <button onclick={() => rename(p)}>{t('settings.generation.rename')}</button>
          <button class="danger" onclick={() => remove(p)}>{t('common.action.delete')}</button>
        </li>
      {/each}
      {#each imported as p (p.id)}
        <li class={{ on: editing === `preset:${p.id}` }}>
          <button class="link" onclick={() => edit(`preset:${p.id}`)}>{p.name}</button>
          <span class="muted small">{t('settings.generation.fromSillyTavern')}</span>
          <span class="grow"></span>
          <button onclick={() => adopt(p)} title={t('settings.generation.useValuesHelp')}>{t('settings.generation.useValues')}</button>
          <button class="danger" onclick={() => remove(p)}>{t('common.action.delete')}</button>
        </li>
      {/each}
    </ul>
    <form class="row" onsubmit={(e) => { e.preventDefault(); create(); }}>
      <input placeholder={t('settings.generation.newName')} bind:value={newName} maxlength="200" />
      <button type="submit">{t('settings.generation.add')}</button>
    </form>
  </section>

  <section>
    <h2>{t('settings.generation.editing', { name: label(editing) })}</h2>
    {#if !scope.loaded}
      <p class="muted">{t('common.state.loading')}</p>
    {:else}
      <div class="grid">
        <label>
          <span>{t('settings.generation.replyLength')}</span>
          <input type="number" min="1" max="16384" value={scope.get<number | string>('max_tokens', '')} placeholder="300" onchange={(e) => setNumber('max_tokens', e.currentTarget.value)} />
        </label>
        <label>
          <span>{t('settings.generation.contextSize')}</span>
          <input type="number" min="256" max="1048576" value={scope.get<number | string>('context_length', '')} placeholder={t('settings.generation.fromBackend')} onchange={(e) => setNumber('context_length', e.currentTarget.value)} />
        </label>
      </div>
      <h3>{t('settings.generation.samplersTitle')}</h3>
      <div class="grid">
        {#each SAMPLERS as s (s.key)}
          <label title={s.hint ? t(s.hint) : ''}>
            <span>{t(s.label)}</span>
            <input type="number" step={s.step} value={sampler(s.key)} placeholder={t('settings.generation.default')} onchange={(e) => setSampler(s.key, e.currentTarget.value)} />
            {#if s.hint}<small class="muted">{t(s.hint)}</small>{/if}
          </label>
        {/each}
      </div>
      <h3>{t('settings.generation.worldInfoTitle')}</h3>
      <div class="grid">
        <label>
          <span>{t('settings.generation.scanDepth')}</span>
          <input type="number" min="0" max="1000" value={scope.get<number | string>('lore_scan_depth', '')} placeholder="2" onchange={(e) => setNumber('lore_scan_depth', e.currentTarget.value)} />
        </label>
        <label>
          <span>{t('settings.generation.budget')}</span>
          <input type="number" min="0" value={scope.get<number | string>('lore_budget', '')} placeholder={t('settings.generation.quarterContext')} onchange={(e) => setNumber('lore_budget', e.currentTarget.value)} />
        </label>
      </div>
      {#if editing === 'user'}
        <h3>{t('settings.generation.systemPromptTitle')}</h3>
        <ExpandBox label={t('settings.generation.systemPromptTitle')}><textarea rows="4" value={scope.get<string>('system_prompt', '')} placeholder={t('settings.generation.systemPromptPlaceholder')} onchange={(e) => scope.set('system_prompt', e.currentTarget.value.trim() ? e.currentTarget.value : null)}></textarea></ExpandBox>
      {/if}
    {/if}
  </section>
</div>

<style>
  .gen { padding: 16px; max-width: 760px; display: grid; gap: 18px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: 22px; }
  h2 { margin: 0 0 6px; font-size: 15px; }
  h3 { margin: 12px 0 6px; font-size: 14px; }
  p { margin: 0; }
  section { display: grid; gap: 6px; }
  ul { list-style: none; padding: 0; margin: 0; display: grid; gap: 4px; }
  li { display: flex; gap: 8px; align-items: center; background: var(--panel); border-radius: 8px; padding: 6px 10px; flex-wrap: wrap; }
  li.on { outline: 1px solid var(--accent); }
  .grow { flex: 1; }
  .link { background: none; border: none; color: var(--text); padding: 0; cursor: pointer; font: inherit; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  .row input { flex: 1; min-width: 180px; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(200px, 1fr)); gap: 10px; }
  .grid label { display: grid; gap: 3px; }
  .grid span { font-size: 13px; }
  small, .small { font-size: 11px; }
  .tag { font-size: 11px; padding: 1px 6px; border-radius: 6px; background: var(--accent); color: var(--bg); }
  textarea { width: 100%; font-family: inherit; }
  .danger { color: var(--danger); }
</style>
