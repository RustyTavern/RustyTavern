<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- One profile (#1215): its name and model, and the settings it has of its
     own. Made anew for each profile. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { http, newOpId } from '../../lib/api/http';
  import { isChatKind } from '../../lib/api/backends';
  import type { Connection, DuplicateConnection, Tool, TrashTarget, UpdateConnection } from '../../lib/api/types';
  import { app, errText } from '../../lib/app.svelte';
  import { toolAbout, toolName, toolPermission } from '../../lib/chat/toolCalls';
  import { capsSummary, modelGone, modelOptions, pickedModel } from '../../lib/connections/add';
  import { t } from '../../lib/i18n/index.svelte';
  import { SYSTEM_PROMPT, TOOL_ROUNDS_FIELD } from '../../lib/settings/generationFields';
  import { Picked } from '../../lib/settings/picked.svelte';
  import { wanted } from '../../lib/settings/wanted.svelte';
  import { askText } from '../../lib/ui/dialog.svelte';
  import PickedChoice from '../settings/PickedChoice.svelte';
  import PickedRow from '../settings/PickedRow.svelte';
  import PromptOrder from '../settings/PromptOrder.svelte';
  import ReplyFields from '../settings/ReplyFields.svelte';
  import SettingRow from '../ui/SettingRow.svelte';
  import ModelSelect from './ModelSelect.svelte';

  interface Props {
    /** The profile as the list had it. */
    opened: Connection;
    onback: () => void;
    onopen: (profile: Connection) => void;
  }
  let { opened, onback, onopen }: Props = $props();

  const id = $props.id();
  // svelte-ignore state_referenced_locally
  const profile = opened.id;
  const place = `connection:${profile}`;
  const picked = new Picked();
  /** As it was last read or saved here. The list can be a moment behind. */
  // svelte-ignore state_referenced_locally
  let seen = $state.raw(opened);
  const c = $derived.by(() => {
    const listed = picked.connections.find((x) => x.id === profile);
    return listed && listed.rev >= seen.rev ? listed : seen;
  });

  let formats = $state.raw<string[]>([]);
  let tools = $state.raw<Tool[]>([]);
  let leaving = false;

  onMount(() => {
    void load();
    return picked.start(place);
  });
  async function load() {
    try {
      const [f, all] = await Promise.all([http.get<{ built_in: { name: string }[] }>('/api/formats'), http.get<Tool[]>('/api/tools')]);
      formats = f.built_in.map((x) => x.name);
      tools = all;
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  // A place that was deleted makes `picked` go back to all chats.
  $effect(() => {
    if (picked.place === place || leaving) return;
    leaving = true;
    app.toast(t('settings.connections.profile.gone'), 'info');
    onback();
  });

  let last: Promise<unknown> = Promise.resolve();
  /** Saves in turn, each from the revision the one before it left. */
  function update(change: { name: string } | { model: string }): Promise<unknown> {
    last = last.then(async () => {
      const body: UpdateConnection = { op_id: newOpId(), base_rev: c.rev, ...change };
      try {
        seen = await http.post<Connection>(`/api/connections/${profile}/update`, body);
      } catch (e) {
        app.toast(errText(e), 'error');
        const now = await http.get<Connection[]>('/api/connections').catch(() => []);
        seen = now.find((x) => x.id === profile) ?? seen;
      }
    });
    return last;
  }

  async function rename(box: HTMLInputElement) {
    const name = box.value.trim();
    if (name && name !== c.name) await update({ name });
    box.value = c.name;
  }

  async function duplicate() {
    const name = await askText(t('settings.connections.profile.copyName'), { value: t('settings.connections.profile.copyOf', { name: c.name }), confirm: t('settings.connections.profile.duplicate') });
    if (!name) return;
    const body: DuplicateConnection = { op_id: newOpId(), name, settings: true };
    try {
      onopen(await http.post<Connection>(`/api/connections/${profile}/duplicate`, body));
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function remove() {
    const body: TrashTarget = { op_id: newOpId(), kind: 'connection', id: profile, base_rev: c.rev };
    leaving = true;
    try {
      await http.post('/api/trash/delete', body);
      onback();
    } catch (e) {
      leaving = false;
      app.toast(errText(e), 'error');
    }
  }

  const noChoice = $derived(modelOptions(c.caps, pickedModel(c), true).length === 0);
  const modelNote = $derived.by(() => {
    if (modelGone(c.caps)) return t('settings.connections.modelGone', { model: c.caps.model ?? '' });
    return c.caps.unchecked ? t('settings.connections.unchecked') : undefined;
  });
  const presets = $derived([...picked.presets].sort((a, b) => a.section.localeCompare(b.section)).map((p) => ({ value: String(p.id), label: p.name, group: p.section || undefined })));
  const widerPreset = $derived(picked.presets.find((p) => p.id === app.userSettings['preset']?.value)?.name ?? t('settings.overview.noPreset'));

  const chat = $derived(isChatKind(c.kind));
  const formatName = (v: string) => (v === 'auto' ? t('settings.promptFormat.auto') : v);
  const custom = $derived(Object.keys((app.userSettings['instruct_templates']?.value as Record<string, unknown> | undefined) ?? {}));
  const formatOptions = $derived([
    { value: 'auto', label: formatName('auto') },
    ...formats.map((f) => ({ value: f, label: f })),
    ...custom.map((name) => ({ value: name, label: t('settings.promptFormat.yours', { name }) })),
  ]);
  const widerFormat = $derived(formatName(String(picked.inUse?.values['instruct_format']?.wider?.value ?? 'auto')));

  const SAY = { ask: 'settings.tools.ask', always: 'settings.tools.always', off: 'settings.tools.off' } as const;

  function editPlace(to: string) {
    wanted.prompt = to;
    void app.openSettingsPage('prompt');
  }
</script>

<div class="profile">
  <div><button onclick={onback}>{t('settings.connections.profile.back')}</button></div>
  <h1>{c.name}</h1>
  <p class="muted small">{capsSummary(c.caps)} · <code>{c.base_url}</code></p>
  <p class="muted">{t('settings.connections.profile.about')}</p>

  {#if !picked.ready || picked.place !== place}
    <p class="muted">{t('common.state.loading')}</p>
  {:else}
    <section>
      <div class="named">
        <label for="{id}-name">{t('settings.connections.profile.name')}</label>
        <input id="{id}-name" value={c.name} maxlength="200" onchange={(e) => void rename(e.currentTarget)} />
      </div>
      <SettingRow setting="connections.model" name={t('settings.connections.profile.model')} named note={modelNote}>
        {#snippet field()}
          {#if noChoice}<span>{c.caps.model ?? t('settings.connections.loadedModel')}</span>{/if}
          <ModelSelect profile={c} label={t('settings.connections.profile.model')} single onpick={(model) => void update({ model })} />
        {/snippet}
      </SettingRow>
      <PickedChoice
        {picked}
        setting="preset"
        name={t('settings.connections.profile.preset')}
        help={t('settings.connections.profile.presetAbout')}
        same={widerPreset}
        options={presets}
        gone={() => t('settings.connections.profile.deletedPreset')}
        store={Number}
      />
    </section>

    <ReplyFields {picked} />

    <section aria-labelledby="{id}-prompt">
      <h2 id="{id}-prompt">{t('settings.index.page.prompt')}</h2>
      <PickedRow {picked} field={SYSTEM_PROMPT} />
      <PickedChoice
        {picked}
        setting="instruct_format"
        name={t('settings.promptFormat.instructTitle')}
        help={chat ? t('settings.connections.profile.formatChat') : t('settings.connections.profile.formatAbout')}
        same={widerFormat}
        options={formatOptions}
        gone={(name) => t('settings.connections.profile.deletedFormat', { name })}
        disabled={chat}
      />
      <div class="order"><PromptOrder editing={place} presets={picked.presets} connections={picked.connections} onedit={editPlace} /></div>
    </section>

    <section aria-labelledby="{id}-tools">
      <h2 id="{id}-tools">{t('settings.connections.profile.tools')}</h2>
      <p class="muted small about">{t('settings.connections.profile.toolsAbout')}</p>
      <PickedRow {picked} field={TOOL_ROUNDS_FIELD} />
      {#each tools as tool (tool.name)}
        {const name = $derived(toolName(tool.name, tool.label))}
        {const wide = $derived(toolPermission(tool, app.userSettings))}
        {#if wide === 'off'}
          <SettingRow setting="tool.{tool.name}" {name} help={toolAbout(tool.name, tool.description)} named>
            {#snippet field()}<span class="muted small">{t('settings.connections.profile.toolOff')}</span>{/snippet}
          </SettingRow>
        {:else}
          <PickedChoice
            {picked}
            setting="tool.{tool.name}"
            {name}
            help={toolAbout(tool.name, tool.description)}
            same={tool.question ? t('settings.tools.on') : t(SAY[wide])}
            options={[{ value: 'off', label: t('settings.tools.off') }]}
          />
        {/if}
      {/each}
    </section>

    <div class="row">
      <button onclick={duplicate}>{t('settings.connections.profile.duplicate')}</button>
      <button class="danger" onclick={remove}>{t('settings.connections.profile.remove')}</button>
    </div>
  {/if}
</div>

<style>
  .profile { display: grid; grid-template-columns: minmax(0, 1fr); gap: 14px; }
  h1 { margin: 0; font-size: var(--text-4xl); overflow-wrap: anywhere; }
  h2 { margin: 0; padding: 12px 0 8px; font-size: var(--text-base); }
  p { margin: 0; }
  code { overflow-wrap: anywhere; }
  .small { font-size: var(--text-sm); }
  section { min-width: 0; padding: 0 16px; background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); }
  section > :global(.setting), .order { border-top: 1px solid var(--border); }
  .order { padding-bottom: 14px; }
  .about { padding-bottom: 12px; }
  .named { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 8px 20px; padding: 12px 0; }
  .named input { flex: 0 1 320px; min-width: 0; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
</style>
