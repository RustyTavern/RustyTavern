<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Samplers, reply length and presets (GEN-05, SYS-17). A preset is a
     named settings scope; the active one applies between the connection and
     the character, so a chat can still override a single value. -->
<script lang="ts">
  import ExpandBox from '../ui/ExpandBox.svelte';
  import { askConfirm, askText } from '../../lib/ui/dialog.svelte';
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId, qs } from '../../lib/api/http';
  import { ScopeSettings, num } from '../../lib/settings/scope.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import PromptOrder from './PromptOrder.svelte';
  import PresetPicker from '../ui/PresetPicker.svelte';
  import InfoPopover from '../ui/InfoPopover.svelte';
  import Select from '../ui/Select.svelte';
  import { BUILT_IN, FINISH_BUDGET, SAMPLERS } from '../../lib/settings/generationFields';

  interface Preset {
    id: number;
    kind: string;
    name: string;
    rev: number;
    section: string;
    data: unknown;
    /** Settings the numbers of an imported file stand for. */
    values: Record<string, number>;
    /** Its prompt entries give the prompt its order. */
    has_order: boolean;
  }

  interface Conn {
    id: number;
    name: string;
  }

  let presets = $state<Preset[]>([]);
  /** Connections have their own scope, between your defaults and a preset. */
  let connections = $state<Conn[]>([]);
  let editing = $state('user');
  const scope = new ScopeSettings('user');
  let newName = $state('');
  let error = $state('');
  let fileInput: HTMLInputElement | undefined = $state();

  const active = $derived(app.userSettings['preset']?.value as number | undefined);
  const ours = $derived(presets.filter((p) => p.kind === 'generation'));
  const imported = $derived(presets.filter((p) => p.kind === 'text_completion' || p.kind === 'chat_completion'));
  /** Older settings keep all samplers in one `samplers` object; new saves
   *  use one `sampler.<name>` key each, so two tabs never collide. */
  const legacy = $derived(scope.get<Record<string, number>>('samplers', {}));
  function sampler(key: string): number | '' {
    const v = scope.get<number | null>(`sampler.${key}`, null);
    return v ?? legacy[key] ?? '';
  }

  /** Your defaults and your own presets hold a system prompt. */
  const hasPrompt = $derived(editing === 'user' || ours.some((p) => editing === `preset:${p.id}`));

  /** What an empty field uses: the value in the file of the preset being
   *  edited, else `fallback`. */
  function unset(key: string, fallback: string): string {
    const v = presets.find((p) => editing === `preset:${p.id}`)?.values?.[key];
    return typeof v === 'number' ? String(v) : fallback;
  }

  async function loadPresets() {
    try {
      presets = await http.get<Preset[]>('/api/presets');
    } catch (e) {
      error = errText(e);
    }
  }

  async function loadConnections() {
    try {
      connections = await http.get<Conn[]>('/api/connections');
    } catch (e) {
      error = errText(e);
    }
  }

  /** `finish_sentences` as a pick: unset falls back to the wider scope. */
  const finishPick = $derived.by(() => {
    const v = scope.get<boolean | null>('finish_sentences', null);
    return v === null ? '' : v ? 'on' : 'off';
  });
  const finishOptions = $derived([
    { value: '', label: editing === 'user' ? t('settings.generation.finishBuiltIn') : t('settings.generation.finishUnset') },
    { value: 'on', label: t('settings.generation.finishOn') },
    { value: 'off', label: t('settings.generation.finishOff') },
  ]);

  onMount(() => {
    loadPresets();
    loadConnections();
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

  async function importFile(file: File | undefined) {
    if (!file) return;
    try {
      const p = await http.post<{ id: number; kind: string; name: string }>('/api/presets/import' + qs({ op_id: newOpId(), name: file.name.replace(/\.json$/i, '') }), file);
      app.toast(t('settings.generation.imported', { name: p.name }));
      await loadPresets();
      if (p.kind === 'generation') edit(`preset:${p.id}`);
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      if (fileInput) fileInput.value = '';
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
    if (s.startsWith('connection:')) {
      const id = Number(s.split(':')[1]);
      return connections.find((c) => c.id === id)?.name ?? s;
    }
    const id = Number(s.split(':')[1]);
    return presets.find((p) => p.id === id)?.name ?? s;
  }
</script>

<div class="gen">
  <h1>{t('settings.index.page.replies')}</h1>
  <p class="muted">{t('settings.generation.intro')}</p>
  {#if error}<p class="error">{error}</p>{/if}

  <section data-setting="preset">
    <h2>{t('settings.generation.activeTitle')}</h2>
    <PresetPicker presets={[...ours, ...imported]} value={active ?? null} none noneLabel={t('settings.generation.none')} label={t('settings.generation.activeTitle')} onpick={(id) => app.setUserSetting('preset', id)} />
  </section>

  <section>
    <h2>{t('settings.generation.presetsTitle')}</h2>
    <ul>
      <li class={{ on: editing === 'user' }} data-setting={hasPrompt ? undefined : 'system_prompt'}>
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
          <button class="danger" onclick={() => remove(p)}>{t('common.action.delete')}</button>
        </li>
      {/each}
    </ul>
    {#if connections.length}
      <h3>{t('settings.generation.connectionsTitle')}</h3>
      <ul>
        {#each connections as c (c.id)}
          <li class={{ on: editing === `connection:${c.id}` }}>
            <button class="link" onclick={() => edit(`connection:${c.id}`)}>{c.name}</button>
            <span class="muted small">{t('settings.generation.connectionScope')}</span>
          </li>
        {/each}
      </ul>
    {/if}
    <form class="row" onsubmit={(e) => { e.preventDefault(); create(); }}>
      <input placeholder={t('settings.generation.newName')} bind:value={newName} maxlength="200" />
      <button type="submit">{t('settings.generation.add')}</button>
      <button type="button" onclick={() => fileInput?.click()}>{t('settings.generation.importFile')}</button>
      <input bind:this={fileInput} hidden type="file" accept=".json,application/json" data-testid="own-preset-file" onchange={(e) => importFile(e.currentTarget.files?.[0])} />
    </form>
  </section>

  <section>
    <h2>{t('settings.generation.editing', { name: label(editing) })}</h2>
    {#if !scope.loaded}
      <p class="muted">{t('common.state.loading')}</p>
    {:else}
      <div class="grid">
        <div class="field" data-setting="max_tokens">
          <span class="lab"><label for="gen-max_tokens">{t('settings.generation.replyLength')}</label><InfoPopover name={t('settings.generation.replyLength')} text={t('settings.generation.help.replyLength')} /></span>
          <input id="gen-max_tokens" type="number" min="1" max="16384" value={scope.get<number | string>('max_tokens', '')} placeholder={unset('max_tokens', String(BUILT_IN.maxTokens))} onchange={(e) => setNumber('max_tokens', e.currentTarget.value)} />
        </div>
        <div class="field" data-setting="context_length">
          <span class="lab"><label for="gen-context_length">{t('settings.generation.contextSize')}</label><InfoPopover name={t('settings.generation.contextSize')} text={t('settings.generation.help.contextSize')} /></span>
          <input id="gen-context_length" type="number" min="256" max="1048576" value={scope.get<number | string>('context_length', '')} placeholder={unset('context_length', t('settings.generation.fromBackend'))} onchange={(e) => setNumber('context_length', e.currentTarget.value)} />
        </div>
      </div>
      <h3>{t('settings.generation.cutOffTitle')}</h3>
      <div class="grid">
        <div class="field" data-setting="finish_sentences">
          <span class="lab"><span>{t('settings.generation.finishSentences')}</span><InfoPopover name={t('settings.generation.finishSentences')} text={t('settings.generation.help.finishSentences')} /></span>
          <Select options={finishOptions} value={finishPick} label={t('settings.generation.finishSentences')} testid="gen-finish_sentences" onchange={(v) => scope.set('finish_sentences', v === '' ? null : v === 'on')} />
        </div>
        <div class="field" data-setting="finish_sentences_tokens">
          <span class="lab"><label for="gen-finish_sentences_tokens">{t('settings.generation.finishBudget')}</label><InfoPopover name={t('settings.generation.finishBudget')} text={t('settings.generation.help.finishBudget')} /></span>
          <input id="gen-finish_sentences_tokens" type="number" min={FINISH_BUDGET.min} max={FINISH_BUDGET.max} value={scope.get<number | string>('finish_sentences_tokens', '')} placeholder={String(BUILT_IN.finishBudget)} onchange={(e) => setNumber('finish_sentences_tokens', e.currentTarget.value)} />
        </div>
      </div>
      <h3>{t('settings.generation.samplersTitle')}</h3>
      <div class="grid">
        {#each SAMPLERS as s (s.key)}
          <div class="field" data-setting={`sampler.${s.key}`}>
            <span class="lab"><label for="gen-{s.key}">{t(s.label)}</label><InfoPopover name={t(s.label)} text={t(s.help)} /></span>
            <input id="gen-{s.key}" type="number" step={s.step} value={sampler(s.key)} placeholder={unset(`sampler.${s.key}`, t('settings.generation.fromBackend'))} onchange={(e) => setSampler(s.key, e.currentTarget.value)} />
          </div>
        {/each}
      </div>
      <h3>{t('settings.generation.worldInfoTitle')}</h3>
      <div class="grid">
        <div class="field" data-setting="lore_scan_depth">
          <span class="lab"><label for="gen-lore_scan_depth">{t('settings.generation.scanDepth')}</label><InfoPopover name={t('settings.generation.scanDepth')} text={t('settings.generation.help.scanDepth')} /></span>
          <input id="gen-lore_scan_depth" type="number" min="0" max="1000" value={scope.get<number | string>('lore_scan_depth', '')} placeholder={String(BUILT_IN.scanDepth)} onchange={(e) => setNumber('lore_scan_depth', e.currentTarget.value)} />
        </div>
        <div class="field" data-setting="lore_budget">
          <span class="lab"><label for="gen-lore_budget">{t('settings.generation.budget')}</label><InfoPopover name={t('settings.generation.budget')} text={t('settings.generation.help.budget')} /></span>
          <input id="gen-lore_budget" type="number" min="0" value={scope.get<number | string>('lore_budget', '')} placeholder={t('settings.generation.quarterContext')} onchange={(e) => setNumber('lore_budget', e.currentTarget.value)} />
        </div>
      </div>
      {#if hasPrompt}
        <h3 data-setting="system_prompt">{t('settings.generation.systemPromptTitle')} <InfoPopover name={t('settings.generation.systemPromptTitle')} text={t('settings.generation.help.systemPrompt')} /></h3>
        <ExpandBox label={t('settings.generation.systemPromptTitle')}><textarea rows="4" value={scope.get<string>('system_prompt', '')} placeholder={t('settings.generation.systemPromptPlaceholder')} onchange={(e) => scope.set('system_prompt', e.currentTarget.value.trim() ? e.currentTarget.value : null)}></textarea></ExpandBox>
      {/if}
      {#key editing}<PromptOrder {editing} {presets} {connections} onedit={edit} />{/key}
    {/if}
  </section>
</div>

<style>
  .gen { padding: 16px; max-width: 760px; display: grid; gap: 18px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: var(--text-4xl); }
  h2 { margin: 0 0 6px; font-size: var(--text-base); }
  h3 { margin: 12px 0 6px; font-size: var(--text-lg); }
  p { margin: 0; }
  section { display: grid; gap: 6px; }
  ul { list-style: none; padding: 0; margin: 0; display: grid; gap: 4px; }
  li { display: flex; gap: 8px; align-items: center; background: var(--panel); border-radius: var(--radius-md); padding: 6px 10px; flex-wrap: wrap; }
  li.on { outline: 1px solid var(--accent); }
  .grow { flex: 1; }
  .link { background: none; border: none; color: var(--text); padding: 0; cursor: pointer; font: inherit; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  .row input { flex: 1; min-width: 180px; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(200px, 1fr)); gap: 10px; }
  .field { display: grid; grid-template-columns: minmax(0, 1fr); gap: 3px; align-content: start; }
  .field input { width: 100%; }
  .lab { display: flex; align-items: center; gap: 2px; font-size: var(--text-md); }
  .small { font-size: var(--text-xs); }
  .tag { font-size: var(--text-xs); padding: 1px 6px; border-radius: var(--radius-sm); background: var(--accent); color: var(--bg); }
  textarea { width: 100%; font-family: inherit; }
  .danger { color: var(--danger); }
</style>
