<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- What the model reads before it writes: the system prompt and the order of
     the prompt's parts (PRM-18) for the picked place, then for all chats the
     instruct formats (PRM-02), custom templates and macro variables (PRM-03).
     Formats are picked by name; "auto" follows the model. Custom templates
     live in the `instruct_templates` setting, one key, saved whole with its
     revision. -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import SettingRow from '../ui/SettingRow.svelte';
  import ExpandBox from '../ui/ExpandBox.svelte';
  import { askConfirm } from '../../lib/ui/dialog.svelte';
  import { onMount, untrack } from 'svelte';
  import PickedPlace from './PickedPlace.svelte';
  import PickedRow from './PickedRow.svelte';
  import PromptOrder from './PromptOrder.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, qs } from '../../lib/api/http';
  import { ScopeSettings } from '../../lib/settings/scope.svelte';
  import { BACKEND_NAMES, isChatKind } from '../../lib/api/backends';
  import { around, t } from '../../lib/i18n/index.svelte';
  import { SYSTEM_PROMPT } from '../../lib/settings/generationFields';
  import { Picked } from '../../lib/settings/picked.svelte';
  import { wanted } from '../../lib/settings/wanted.svelte';

  interface Format {
    name: string;
    system_prefix: string;
    system_suffix: string;
    user_prefix: string;
    user_suffix: string;
    char_prefix: string;
    char_suffix: string;
    names: boolean;
    stop: string[];
    story?: string | null;
  }

  const FIELDS = [
    { key: 'system_prefix', label: 'settings.promptFormat.field.systemPrefix' },
    { key: 'system_suffix', label: 'settings.promptFormat.field.systemSuffix' },
    { key: 'user_prefix', label: 'settings.promptFormat.field.userPrefix' },
    { key: 'user_suffix', label: 'settings.promptFormat.field.userSuffix' },
    { key: 'char_prefix', label: 'settings.promptFormat.field.charPrefix' },
    { key: 'char_suffix', label: 'settings.promptFormat.field.charSuffix' },
  ] as const satisfies readonly { key: keyof Format; label: string }[];
  // An example of what the user types into a story layout: prompt text, not UI.
  const STORY_EXAMPLE = '{{description}}\n{{personality}}\nScenario: {{scenario}}\n{{persona}}';
  const STORY_FIELDS = ['{{description}}', '{{personality}}', '{{scenario}}', '{{persona}}', '{{char}}'].join(', ');

  const user = new ScopeSettings('user');
  const picked = new Picked();
  let builtIn = $state<Format[]>([]);
  // Imported SillyTavern templates and system prompts (#273). Picking one
  // copies it into your templates, so later edits there do not change it.
  let imported = $state<{ preset_id: number; format: Format }[]>([]);
  let systemPrompts = $state<{ preset_id: number; name: string; content: string }[]>([]);
  let auto = $state('plain');
  let model = $state('');
  let draft = $state<Format | null>(null);
  let stopText = $state('');

  const current = $derived(user.get<string>('instruct_format', 'auto'));
  const custom = $derived(user.get<Record<string, Format>>('instruct_templates', {}));
  const globals = $derived(user.get<Record<string, unknown>>('global_variables', {}));
  const utc = $derived(user.get<number | null>('utc_offset_minutes', null));

  async function loadFormats() {
    try {
      const r = await http.get<{
        built_in: Format[];
        auto: string;
        imported?: { preset_id: number; format: Format }[];
        system_prompts?: { preset_id: number; name: string; content: string }[];
      }>('/api/formats' + qs({ model: model || undefined }));
      builtIn = r.built_in;
      auto = r.auto;
      imported = r.imported ?? [];
      systemPrompts = r.system_prompts ?? [];
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  // Chat services take messages, so no instruct format applies to them.
  const replyConn = $derived(picked.connections.find((c) => c.id === app.userSettings['connection']?.value));
  const chatConn = $derived(replyConn && isChatKind(replyConn.kind) ? replyConn : null);

  // Another page asked for a place. This page may have been open already.
  $effect(() => {
    const place = wanted.prompt;
    if (place === null) return;
    wanted.prompt = null;
    void untrack(() => picked.pick(place));
  });

  onMount(() => {
    user.load();
    loadFormats();
    const stops = [picked.start(), user.follow()];
    return () => stops.forEach((stop) => stop());
  });

  /** A name for an adopted template that does not clash with a built-in
   *  format or a different template of yours. */
  function adoptName(f: Format): string {
    let name = f.name.trim() || t('settings.promptFormat.imported');
    const taken = (n: string) => n === 'auto' || builtIn.some((b) => b.name === n) || (custom[n] && JSON.stringify(custom[n]) !== JSON.stringify({ ...f, name: n }));
    if (taken(name)) name = t('settings.promptFormat.importedName', { name });
    let i = 2;
    const base = name;
    while (taken(name)) name = `${base} ${i++}`;
    return name;
  }

  async function pickFormat(value: string) {
    if (value.startsWith('imported:')) {
      const item = imported.find((x) => String(x.preset_id) === value.slice('imported:'.length));
      if (!item) return;
      const name = adoptName(item.format);
      if (!custom[name] && !(await user.set('instruct_templates', { ...custom, [name]: { ...item.format, name } }))) return;
      await user.set('instruct_format', name);
      app.toast(t('settings.promptFormat.adopted', { name }));
      return;
    }
    await user.set('instruct_format', value === 'auto' ? null : value);
  }

  async function pickSystemPrompt(id: string) {
    const p = systemPrompts.find((x) => String(x.preset_id) === id);
    if (p && (await picked.settings.set('system_prompt', p.content))) app.toast(t('settings.promptFormat.systemPromptSet', { name: p.name }));
  }

  function startNew(from?: Format) {
    const base = from ?? builtIn.find((f) => f.name === 'chatml') ?? builtIn[0];
    if (!base) return;
    draft = { ...base, stop: [...base.stop], name: from && custom[from.name] ? from.name : `${base.name}-custom` };
    stopText = draft.stop.join('\n');
  }

  async function saveDraft() {
    if (!draft) return;
    const name = draft.name.trim();
    if (!name || name === 'auto' || builtIn.some((f) => f.name === name)) {
      app.toast(t('settings.promptFormat.badName'), 'error');
      return;
    }
    const f: Format = { ...draft, name, stop: stopText.split('\n').map((s) => s).filter((s) => s.length > 0) };
    if (f.story !== undefined && f.story !== null && !f.story.trim()) f.story = null;
    if (await user.set('instruct_templates', { ...custom, [name]: f })) draft = null;
  }

  async function removeCustom(name: string) {
    if (!await askConfirm(t('settings.promptFormat.deleteConfirm', { name }))) return;
    const next = { ...custom };
    delete next[name];
    await user.set('instruct_templates', Object.keys(next).length ? next : null);
    if (current === name) await user.set('instruct_format', null);
  }

  async function removeGlobal(name: string) {
    const next = { ...globals };
    delete next[name];
    await user.set('global_variables', Object.keys(next).length ? next : null);
  }

  let newVar = $state('');
  let newVal = $state('');
  async function addGlobal(e: SubmitEvent) {
    e.preventDefault();
    const k = newVar.trim();
    if (!k) return;
    if (await user.set('global_variables', { ...globals, [k]: newVal })) {
      newVar = '';
      newVal = '';
    }
  }

  function browserOffset(): number {
    return -new Date().getTimezoneOffset();
  }

  function fmtOffset(m: number): string {
    const sign = m < 0 ? '-' : '+';
    const a = Math.abs(m);
    return `UTC${sign}${String(Math.floor(a / 60)).padStart(2, '0')}:${String(a % 60).padStart(2, '0')}`;
  }

  const chatConnText = $derived(around('settings.promptFormat.chatConnection', 'name', { name: '', backend: chatConn ? BACKEND_NAMES[chatConn.kind] : '' }));
  const autoUses = $derived(around('settings.promptFormat.autoUses', 'format', { format: '' }));
  const savedText = $derived(around('settings.promptFormat.saved', 'value', { value: '' }));
</script>

<div class="pf">
  <h1>{t('settings.index.page.prompt')}</h1>
  <p class="muted">{t('settings.promptFormat.intro')}</p>

  <div class="placed">
    <PickedPlace {picked} setting="prompt.place" />
    {#if !picked.ready}
      <p class="muted">{t('common.state.loading')}</p>
    {:else}
      {#key picked.settings}
        {#if picked.preset?.has_order}
          <p class="entries" data-setting="system_prompt system_prompt.import">{t('settings.promptFormat.entriesInstead', { name: picked.preset.name })}</p>
        {:else}
          <PickedRow {picked} field={SYSTEM_PROMPT} />
          {#if systemPrompts.length}
            <SettingRow setting="system_prompt.import" name={t('settings.promptFormat.importedPrompt')} help={t('settings.promptFormat.importedPromptAbout')} named>
              {#snippet field({ describedby })}
                <Select
                  value=""
                  label={t('settings.promptFormat.importedPrompt')}
                  {describedby}
                  options={[{ value: '', label: t('settings.promptFormat.pickSystemPrompt', { count: systemPrompts.length }), disabled: true }, ...systemPrompts.map((p) => ({ value: String(p.preset_id), label: p.name }))]}
                  onchange={pickSystemPrompt}
                />
              {/snippet}
            </SettingRow>
          {/if}
        {/if}
        <PromptOrder editing={picked.place} presets={picked.presets} connections={picked.connections} onedit={(place) => void picked.pick(place)} />
      {/key}
    {/if}
  </div>

  <section data-setting="instruct_format">
    <h2>{t('settings.promptFormat.instructTitle')}</h2>
    <p class="muted">{t('settings.promptFormat.instructAbout')}</p>
    {#if chatConn}
      <p class="note" role="note">
        {chatConnText[0]}<b>{chatConn.name}</b>{chatConnText[1]}
      </p>
    {/if}
    <Select
      value={current}
      disabled={!!chatConn}
      label={t('settings.promptFormat.instructTitle')}
      options={[
        { value: 'auto', label: t('settings.promptFormat.auto') },
        ...builtIn.map((f) => ({ value: f.name, label: f.name })),
        ...Object.keys(custom).map((n) => ({ value: n, label: t('settings.promptFormat.yours', { name: n }) })),
        ...imported.map((x) => ({
          value: `imported:${x.preset_id}`,
          label: x.format.story ? t('settings.promptFormat.withStory', { name: x.format.name }) : x.format.name,
          group: t('settings.promptFormat.importedGroup')
        }))
      ]}
      onchange={pickFormat}
    />
    <form class="row" onsubmit={(e) => { e.preventDefault(); loadFormats(); }}>
      <input placeholder={t('settings.promptFormat.modelPlaceholder')} bind:value={model} />
      <button type="submit">{t('settings.promptFormat.check')}</button>
      <span class="muted">{autoUses[0]}<b>{auto}</b>{autoUses[1]}</span>
    </form>
  </section>

  <section data-setting="instruct_templates">
    <h2>{t('settings.promptFormat.templatesTitle')}</h2>
    {#if Object.keys(custom).length === 0}<p class="muted">{t('settings.promptFormat.noTemplates')}</p>{/if}
    <ul>
      {#each Object.values(custom) as f (f.name)}
        <li>
          <span>{f.name}</span>
          <span class="grow"></span>
          <button onclick={() => startNew(f)}>{t('common.action.edit')}</button>
          <button class="danger" onclick={() => removeCustom(f.name)}>{t('common.action.delete')}</button>
        </li>
      {/each}
    </ul>
    <div class="row">
      <span class="muted">{t('settings.promptFormat.newFrom')}</span>
      {#each builtIn as f (f.name)}<button onclick={() => startNew(f)}>{f.name}</button>{/each}
    </div>
    {#if draft}
      <div class="editor">
        <label><span>{t('settings.promptFormat.name')}</span><input bind:value={draft.name} maxlength="60" /></label>
        {#each FIELDS as fld (fld.key)}
          <label><span>{t(fld.label)}</span><ExpandBox label={t(fld.label)}><textarea rows="2" bind:value={draft[fld.key] as string}></textarea></ExpandBox></label>
        {/each}
        <label class="check"><input type="checkbox" bind:checked={draft.names} /> {t('settings.promptFormat.names')}</label>
        <label><span>{t('settings.promptFormat.stop')}</span><ExpandBox label={t('settings.promptFormat.stop')}><textarea rows="2" bind:value={stopText}></textarea></ExpandBox></label>
        <label>
          <span>{t('settings.promptFormat.story')}</span>
          <ExpandBox label={t('settings.promptFormat.story')}><textarea rows="4" value={draft.story ?? ''} oninput={(e) => draft && (draft.story = e.currentTarget.value)} placeholder={STORY_EXAMPLE}></textarea></ExpandBox>
          <small class="muted">{t('settings.promptFormat.storyHelp', { fields: STORY_FIELDS, last: '{{user}}' })}</small>
        </label>
        <div class="row">
          <button onclick={saveDraft}>{t('settings.promptFormat.saveTemplate')}</button>
          <button onclick={() => (draft = null)}>{t('common.action.cancel')}</button>
        </div>
      </div>
    {/if}
  </section>

  <section data-setting="utc_offset_minutes">
    <h2>{t('settings.promptFormat.timeZoneTitle')}</h2>
    <p class="muted">{t('settings.promptFormat.timeZoneAbout', { time: '{{time}}', date: '{{date}}', weekday: '{{weekday}}', offset: fmtOffset(browserOffset()) })}</p>
    <div class="row">
      <span>{savedText[0]}<b>{utc === null ? t('settings.promptFormat.notSet') : fmtOffset(utc)}</b>{savedText[1]}</span>
      {#if utc !== browserOffset()}<button onclick={() => user.set('utc_offset_minutes', browserOffset())}>{t('settings.promptFormat.useDevice')}</button>{/if}
    </div>
  </section>

  <section data-setting="global_variables">
    <h2>{t('settings.promptFormat.globalsTitle')}</h2>
    <p class="muted">{t('settings.promptFormat.globalsAbout', { get: '{{getglobalvar::name}}', set: '{{setglobalvar::name::value}}' })}</p>
    {#if Object.keys(globals).length === 0}<p class="muted">{t('settings.promptFormat.noGlobals')}</p>{/if}
    <ul>
      {#each Object.entries(globals) as [k, v] (k)}
        <li>
          <code>{k}</code><span class="grow">{String(v)}</span>
          <button class="danger" onclick={() => removeGlobal(k)}>{t('settings.promptFormat.remove')}</button>
        </li>
      {/each}
    </ul>
    <form class="row" onsubmit={addGlobal}>
      <input placeholder={t('settings.promptFormat.varName')} bind:value={newVar} maxlength="100" />
      <input placeholder={t('settings.promptFormat.varValue')} bind:value={newVal} />
      <button type="submit">{t('settings.promptFormat.set')}</button>
    </form>
  </section>
</div>

<style>
  .note { border-left: 3px solid var(--accent); padding: 4px 8px; background: var(--bg-2); border-radius: var(--radius-xs); }
  .pf { padding: 16px; max-width: 760px; display: grid; grid-template-columns: minmax(0, 1fr); gap: 18px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: var(--text-4xl); }
  h2 { margin: 0 0 6px; font-size: var(--text-base); }
  p { margin: 0; }
  section { display: grid; gap: 8px; }
  ul { list-style: none; padding: 0; margin: 0; display: grid; gap: 4px; }
  li { display: flex; gap: 10px; align-items: center; background: var(--panel); border-radius: var(--radius-md); padding: 6px 10px; flex-wrap: wrap; }
  .grow { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  .row input { flex: 1; min-width: 140px; }
  .editor { display: grid; gap: 8px; background: var(--panel); border-radius: var(--radius-md); padding: 10px; }
  .editor label { display: grid; gap: 3px; }
  .editor .check { display: flex; gap: 8px; align-items: center; }
  .editor span { font-size: var(--text-md); }
  textarea { width: 100%; font-family: var(--mono); font-size: var(--code-box-size); }
  small { font-size: var(--text-xs); }
  .danger { color: var(--danger); }
  .placed { min-width: 0; padding: 0 16px 14px; background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); }
  .placed :global(.setting + .setting), .entries { border-top: 1px solid var(--border); }
  .entries { padding: 12px 0; }
</style>
