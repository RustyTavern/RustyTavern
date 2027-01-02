<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Presets (PRM-06, SYS-17): yours and the ones from SillyTavern files. Pick
     the one in use, add, copy, rename, delete, import and export them, group
     them into sections and edit one, a key at a time. The values of a preset
     and its system prompt are edited on their own pages. A chat
     completion preset's prompt entries can be grouped into collapsible
     sections, switched a section at a time and reordered by drag (mouse or
     touch) or with the arrow buttons. -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import ExpandBox from '../ui/ExpandBox.svelte';
  import { onMount, tick, untrack } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, http, newOpId, qs } from '../../lib/api/http';
  import { t, tDynamic, type Key } from '../../lib/i18n/index.svelte';
  import PresetPicker from '../ui/PresetPicker.svelte';
  import IconButton from '../ui/IconButton.svelte';
  import { askConfirm, askText } from '../../lib/ui/dialog.svelte';
  import { REPLY_KINDS } from '../../lib/settings/picked.svelte';
  import Icon from '../ui/Icon.svelte';
  import { PresetSaves, type Change, type Edit } from '../../lib/settings/preset-saves';
  import { wanted } from '../../lib/settings/wanted.svelte';
  import { RowDrag } from '../../lib/ui/rowDrag.svelte';
  import ToolEntryEditor from './ToolEntryEditor.svelte';
  import type { Tool } from '../../lib/api/types';
  import {
    TOOL_FIELD,
    TOOL_TEXT,
    answeredTools,
    applyKey,
    block,
    freeToolName,
    fromRows,
    groupPresets,
    members,
    move,
    plainFields, removedFields,
    promptEntry,
    promptOrder,
    promptSections,
    sectionNames,
    stepTarget,
    switchSection,
    toRows,
    toolOf,
    withOrder,
    type Preset,
    type PresetSummary,
    type PromptEntry,
    type OrderItem,
    type PromptSection,
    type Row,
    type ToolEntry,
    type ToolEntryType,
  } from '../../lib/settings/presets';

  const KINDS = ['chat_completion', 'text_completion', 'instruct', 'context', 'system_prompt', 'reasoning'] as const;

  interface PresetEvent {
    op: string;
    preset: PresetSummary;
    changes?: { key: string; value: unknown; rev: number }[];
  }

  let presets = $state<PresetSummary[]>([]);
  let selected = $state<number | null>(null);
  let detail = $state<Preset | null>(null);
  let importKind = $state('');
  let newName = $state('');
  let query = $state('');
  let heading: HTMLHeadingElement | undefined = $state();
  let main: HTMLDivElement | undefined = $state();

  const active = $derived(app.userSettings['preset']?.value as number | undefined);
  const usable = $derived(presets.filter((p) => REPLY_KINDS.includes(p.kind)));
  const lists = $derived(
    [
      { title: t('settings.presets.yours'), own: true, all: presets.filter((p) => p.kind === 'generation') },
      { title: t('settings.presets.fromSillyTavern'), own: false, all: presets.filter((p) => p.kind !== 'generation') },
    ]
      .filter((l) => l.all.length)
      .map((l) => ({ ...l, groups: groupPresets(l.all, query) })),
  );
  /** Edits the server refused because another tab saved those keys first. */
  let conflict = $state.raw<Edit[] | null>(null);
  const shownOf = (p: Preset): Preset => (detail?.id === p.id ? detail : p);
  /** A conflict shows the current values and offers keep mine or take theirs. */
  const saves = new PresetSaves({
    current: shownOf,
    send: (id, changes) => http.post(`/api/presets/${id}/edit`, { op_id: newOpId(), changes }),
    async refused(edit) {
      const keep = [...(conflict ?? []).filter((e) => e.preset.id === edit.preset.id), edit];
      await load(edit.preset.id);
      conflict = keep;
    },
    failed: (e) => app.toast(errText(e), 'error'),
    saved(edit) {
      const left = conflict?.filter((e) => !edit.field || e.field !== edit.field || e.preset.id !== edit.preset.id);
      conflict = left?.length ? left : null;
    },
  });
  /** The section name last saved here. */
  let ownSection: string | null = null;
  let collapsed = $state<Record<string, boolean>>({});
  let openEntry = $state<string | null>(null);
  const drag = new RowDrag((from, before) => moveRow(from, before));
  let fileInput: HTMLInputElement | undefined = $state();

  const rowsOf = (p: Preset): Row[] => toRows(promptOrder(p.data), promptSections(p.layout));
  const rows = $derived<Row[]>(detail ? rowsOf(detail) : []);
  const isChat = $derived(detail?.kind === 'chat_completion' || (detail ? Array.isArray(detail.data.prompts) : false));
  /** RustyTavern's own presets hold tool entries only (PRM-16). */
  const isOwn = $derived(detail?.kind === 'generation');
  let tools = $state<Tool[]>([]);
  const TYPES: ToolEntryType[] = ['declare', 'state', 'call'];
  const fields = $derived(detail ? plainFields(detail.data) : []);
  const removed = $derived(detail ? removedFields(detail) : []);
  const sections = $derived(sectionNames(presets));

  /** Rows hidden inside a collapsed section. */
  const hidden = $derived.by(() => {
    const out = new Set<number>();
    rows.forEach((r, i) => {
      if (r.kind === 'section' && collapsed[r.section.id]) {
        const [s, e] = block(rows, i);
        for (let j = s + 1; j < e; j++) out.add(j);
      }
    });
    return out;
  });

  const KIND_LABELS: Record<string, Key> = {
    chat_completion: 'settings.presets.kind.chatCompletion',
    text_completion: 'settings.presets.kind.textCompletion',
    instruct: 'settings.presets.kind.instruct',
    context: 'settings.presets.kind.context',
    system_prompt: 'settings.presets.kind.systemPrompt',
    reasoning: 'settings.presets.kind.reasoning',
    koboldai: 'settings.presets.kind.koboldai',
    novelai: 'settings.presets.kind.novelai',
    generation: 'settings.presets.kind.generation',
  };

  function kindLabel(kind: string): string {
    const k = KIND_LABELS[kind];
    return (k && tDynamic(k)) || kind;
  }

  async function loadList() {
    try {
      presets = await http.get<PresetSummary[]>('/api/presets');
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  /** Opens a preset from the list, or goes back to the list. */
  async function show(id: number | null) {
    const was = selected;
    await load(id);
    await tick();
    if (id !== null) {
      heading?.scrollIntoView({ block: 'nearest' });
      heading?.focus({ preventScroll: true });
    } else main?.querySelector<HTMLElement>(`[data-preset="${was}"] button`)?.focus();
  }

  async function create(from?: PresetSummary) {
    const name = from ? t('settings.presets.copyName', { name: from.name }) : newName.trim() || t('settings.presets.newPreset');
    try {
      const p = await http.post<PresetSummary>('/api/presets', { op_id: newOpId(), name, copy_from: from?.id });
      if (!from) newName = '';
      await loadList();
      await show(p.id);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function rename(p: PresetSummary) {
    const name = await askText(t('settings.presets.renamePrompt'), { value: p.name });
    if (!name || name === p.name) return;
    try {
      await http.post(`/api/presets/${p.id}/rename`, { op_id: newOpId(), base_rev: p.rev, name });
    } catch (e) {
      app.toast(errText(e), 'error');
    }
    await loadList();
  }

  async function remove(p: PresetSummary) {
    if (!(await askConfirm(t('settings.presets.trashConfirm', { name: p.name })))) return;
    try {
      await http.post('/api/trash/delete', { op_id: newOpId(), kind: 'preset', id: p.id, base_rev: p.rev });
      if (active === p.id) await app.setUserSetting('preset', null);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
    await loadList();
  }

  function editElsewhere(page: 'replies' | 'prompt', e: MouseEvent) {
    if (!detail) return;
    wanted[page] = `preset:${detail.id}`;
    void app.openSettingsPage(page, e);
  }

  async function load(id: number | null) {
    selected = id;
    conflict = null;
    openEntry = null;
    if (id === null) {
      detail = null;
      return;
    }
    try {
      const d = await http.get<Preset>(`/api/presets/${id}`);
      if (selected === id) detail = { ...d, data: (d.data ?? {}) as Record<string, unknown>, layout: (d.layout ?? {}) as Record<string, unknown> };
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function loadTools() {
    try {
      tools = await http.get<Tool[]>('/api/tools');
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  // Another page asked for a preset. This page may have been open already.
  $effect(() => {
    const id = wanted.preset;
    if (id === null) return;
    wanted.preset = null;
    void untrack(() => load(id));
  });

  onMount(() => {
    void loadList();
    void loadTools();
    return app.onAnyEvent((e) => {
      if (e.kind !== 'preset') return;
      const p = e.payload as PresetEvent;
      void loadList();
      if (!detail || p.preset.id !== detail.id) return;
      // Another tab saved keys of this preset: take each newer one.
      // The event of a save made here can come before its answer.
      let changed = false;
      for (const c of p.changes ?? []) {
        if (c.rev > (detail.revs[c.key] ?? 0)) {
          if (!saves.isOwn(detail.id, c.key, c.value, c.rev)) changed = true;
          applyKey(detail, c.key, JSON.parse(JSON.stringify(c.value)), c.rev);
        }
      }
      if (p.op === 'updated') detail.section = p.preset.section;
      detail.rev = Math.max(detail.rev, p.preset.rev);
      detail.name = p.preset.name;
      if (changed) app.toast(t('settings.presets.updated'), 'info');
    });
  });

  async function importFile(file: File | undefined) {
    if (!file) return;
    try {
      const r = await http.post<{ id: number; name: string; removed: string[] }>(
        '/api/presets/import' + qs({ op_id: newOpId(), name: file.name.replace(/\.json$/i, ''), kind: importKind || undefined }),
        file,
      );
      if (r.removed.length) app.toast(t('settings.presets.leftOut', { name: r.name, fields: r.removed.join(', ') }), 'info');
      else app.toast(t('settings.presets.imported', { name: r.name }));
      await loadList();
      await show(r.id);
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      if (fileInput) fileInput.value = '';
    }
  }

  async function setSection(name: string) {
    if (!detail || name.trim() === detail.section) return;
    const { id, rev, section } = detail;
    const d = detail;
    // In turn with the edits: each of them moves the preset's revision on.
    await saves.run(async () => {
      const now = shownOf(d);
      const base_rev = now.section === section || now.section === ownSection ? now.rev : rev;
      try {
        const p = await http.post<PresetSummary>(`/api/presets/${id}/section`, { op_id: newOpId(), base_rev, section: name });
        ownSection = p.section;
        const shown = shownOf(d);
        shown.section = p.section;
        shown.rev = Math.max(shown.rev, p.rev);
        await loadList();
      } catch (e) {
        app.toast(errText(e), 'error');
        if (e instanceof ApiError && e.code === 'conflict' && detail?.id === id) {
          const keep = conflict;
          await load(id);
          conflict = keep;
        }
      }
    });
  }

  /** Queues an edit. `build` gets the preset as it is when the edit's turn
   *  comes, with the edits before it. */
  function save(build: Edit['build'], field?: string): Promise<boolean> {
    return detail ? saves.add(detail, build, field) : Promise.resolve(false);
  }

  function keepMine() {
    const edits = conflict;
    conflict = null;
    for (const e of edits ?? []) void save(e.build, e.field);
  }

  function setField(key: string, value: string | number | boolean) {
    void save(() => [{ key, value }], key);
  }

  /** An emptied number is taken out of the preset, so it is not sent. */
  function setNumber(key: string, input: HTMLInputElement) {
    if (input.validity.badInput) return;
    // Read now: the edit may run again after the field shows another value.
    const value = input.value === '' ? null : Number(input.value);
    void save(() => [{ key, value }], key);
  }

  const rowKey = (r: Row): string => (r.kind === 'section' ? `s:${r.section.id}` : `e:${r.item.identifier}`);

  function saveRows(change: (rows: Row[]) => Row[]) {
    void save((p) => {
      const old = rowsOf(p);
      const before = fromRows(old);
      const after = fromRows(change(old));
      const changes: Change[] = [];
      if (JSON.stringify(before.order) !== JSON.stringify(after.order)) changes.push({ key: 'prompt_order', value: withOrder(p.data, after.order) });
      if (JSON.stringify(before.sections) !== JSON.stringify(after.sections)) changes.push({ key: 'layout/prompt_sections', value: after.sections });
      return changes;
    });
  }

  /** Changes the row at `i`, wherever it is by the time the edit runs. */
  function saveRow(i: number, change: (rows: Row[], at: number) => Row[]) {
    const row = rows[i];
    if (!row) return;
    const key = rowKey(row);
    saveRows((now) => {
      const at = now.findIndex((r) => rowKey(r) === key);
      return at < 0 ? now : change(now, at);
    });
  }

  function addSection() {
    const id = `s${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
    const name = t('settings.presets.prompts.newSection');
    saveRows((now) => [...now, { kind: 'section', section: { id, name, at: null } }]);
  }

  function renameSection(i: number, name: string) {
    const r = rows[i];
    if (r?.kind !== 'section' || !name.trim() || name === r.section.name) return;
    saveRow(i, (now, at) => now.map((x, j) => (j === at && x.kind === 'section' ? { kind: 'section', section: { ...x.section, name: name.trim() } } : x)));
  }

  function removeSection(i: number) {
    saveRow(i, (now, at) => now.filter((_, j) => j !== at));
  }

  function toggleEntry(i: number, on: boolean) {
    saveRow(i, (now, at) => now.map((x, j) => (j === at && x.kind === 'entry' ? { kind: 'entry', item: { ...x.item, enabled: on } } : x)));
  }

  function switchRows(i: number, on: boolean) {
    saveRow(i, (now, at) => switchSection(now, at, on));
  }

  function saveEntry(id: string, change: (entry: PromptEntry) => Partial<PromptEntry>) {
    void save((p) => {
      const entry = promptEntry(p.data, id);
      return entry ? [{ key: `prompts/${id}`, value: { ...entry, ...change(entry) } }] : [];
    });
  }

  function setText(id: string, field: 'name' | 'content', text: string) {
    saveEntry(id, () => ({ [field]: text }));
  }

  function newTool(type: ToolEntryType, doc: Record<string, unknown>): [string, ToolEntry] {
    if (type === 'declare') return [t('settings.presets.tools.newDeclare'), { type, tool: freeToolName(doc, 'my_tool') }];
    if (type === 'state') return [t('settings.presets.tools.newState'), { type, tool: freeToolName(doc, 'current_state') }];
    const first = tools.find((x) => x.permission !== 'off')?.name ?? answeredTools(doc)[0] ?? tools[0]?.name ?? 'my_tool';
    return [t('settings.presets.tools.newCall'), { type, tool: first }];
  }

  async function addTool(type: ToolEntryType) {
    const id = `tool-${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
    const saved = await save((p) => {
      const [name, tool] = newTool(type, p.data);
      const order = [...promptOrder(p.data), { identifier: id, enabled: true }];
      return [
        { key: `prompts/${id}`, value: { identifier: id, name, role: 'system', content: '', [TOOL_FIELD]: tool } },
        { key: 'prompt_order', value: withOrder(p.data, order) },
      ];
    });
    if (saved) openEntry = id;
  }

  function removeTool(id: string) {
    void save((p) => {
      if (!promptEntry(p.data, id)) return [];
      const order = promptOrder(p.data).filter((o) => o.identifier !== id);
      const changes: Change[] = [
        { key: `prompts/${id}`, value: null },
        { key: 'prompt_order', value: withOrder(p.data, order) },
      ];
      // A section that starts at this entry starts at the one after it.
      const left = fromRows(rowsOf(p).filter((r) => r.kind === 'section' || r.item.identifier !== id));
      if (left.sections.length) changes.push({ key: 'layout/prompt_sections', value: left.sections });
      return changes;
    });
  }

  function entryName(id: string): string {
    return (detail && promptEntry(detail.data, id)?.name) || id;
  }

  /** Moves a row to before the row now at `to`, or to the end. */
  function moveRow(from: number, to: number) {
    const target = rows[to];
    const before = target ? rowKey(target) : null;
    saveRow(from, (now, at) => {
      const i = now.findIndex((r) => rowKey(r) === before);
      return move(now, at, i < 0 ? now.length : i);
    });
  }

  function on(m: OrderItem[]): number {
    return m.filter((x) => x.enabled).length;
  }

  function step(i: number, dir: -1 | 1) {
    saveRow(i, (now, at) => move(now, at, stepTarget(now, at, dir)));
  }
</script>

{#snippet sectionRow(section: PromptSection, i: number, m: OrderItem[])}
  <button
    type="button"
    class={['fold', { open: !collapsed[section.id] }]}
    aria-expanded={!collapsed[section.id]}
    aria-label={collapsed[section.id] ? t('settings.presets.prompts.expand', { name: section.name }) : t('settings.presets.prompts.collapse', { name: section.name })}
    onclick={() => (collapsed[section.id] = !collapsed[section.id])}><Icon name="chevron" /></button>
  <input
    type="checkbox"
    aria-label={t('settings.presets.prompts.sectionSwitch', { name: section.name })}
    checked={m.length > 0 && on(m) === m.length}
    indeterminate={on(m) > 0 && on(m) < m.length}
    disabled={m.length === 0}
    onchange={(e) => switchRows(i, e.currentTarget.checked)}
  />
  <input class="sname grow" aria-label={t('settings.presets.prompts.sectionName')} value={section.name} onchange={(e) => renameSection(i, e.currentTarget.value)} />
  <span class="muted small">{t('settings.presets.prompts.count', { on: on(m), count: m.length })}</span>
  <IconButton icon="trash" label={t('settings.presets.prompts.removeSection')} onclick={() => removeSection(i)} />
{/snippet}

{#snippet entryEditor(entry: PromptEntry | undefined)}
  <div class="entry">
    {#if !entry || entry.marker}
      <p class="muted small">{t('settings.presets.prompts.marker')}</p>
    {:else if toolOf(entry)}
      <ToolEntryEditor name={entry.name ?? ''} tool={toolOf(entry)!} {tools} answered={answeredTools(detail?.data ?? {})} onname={(name) => saveEntry(entry.identifier, () => ({ name }))} onsave={(change) => saveEntry(entry.identifier, (now) => ({ [TOOL_FIELD]: { ...toolOf(now), ...change } }))} />
    {:else}
      <label><span class="small">{t('settings.presets.prompts.name')}</span><input value={entry.name ?? ''} onchange={(e) => setText(entry.identifier, 'name', e.currentTarget.value)} /></label>
      <label><span class="small">{t('settings.presets.prompts.content')}</span><ExpandBox label={t('settings.presets.prompts.content')}><textarea rows="5" value={entry.content ?? ''} onchange={(e) => setText(entry.identifier, 'content', e.currentTarget.value)}></textarea></ExpandBox></label>
    {/if}
  </div>
{/snippet}

<div class="presets" bind:this={main}>
  <h1>{t('settings.index.page.presets')}</h1>
  <p class="muted">{t('settings.presets.intro')}</p>

  <section data-setting="preset">
    <h2>{t('settings.generation.activeTitle')}</h2>
    <PresetPicker presets={usable} value={active ?? null} none noneLabel={t('settings.presets.noneInUse')} label={t('settings.generation.activeTitle')} onpick={(id) => app.setUserSetting('preset', id)} />
    <p class="muted small">{t('settings.presets.activeAbout')}</p>
  </section>

  <!-- The parts a preset does not have are found here, where another one is picked. -->
  <section data-setting={['presets.edit', !(detail && (isChat || isOwn)) && 'presets.prompts', !(detail && isOwn) && 'presets.tools', detail && 'presets.add presets.import'].filter(Boolean).join(' ')}>
    {#if detail}
      <div class="row"><button type="button" onclick={() => void show(null)}>{t('settings.presets.all')}</button></div>
    {:else}
      <form class="row" onsubmit={(e) => { e.preventDefault(); void create(); }}>
        <input class="grow" data-setting="presets.add" placeholder={t('settings.presets.newName')} aria-label={t('settings.presets.newName')} bind:value={newName} maxlength="200" />
        <button type="submit">{t('settings.presets.add')}</button>
      </form>
      <div class="row">
        {#if app.stEnabled}
          <label class="kind">
            <span class="small">{t('settings.presets.kindLabel')}</span>
            <Select value={importKind} options={[{ value: '', label: t('settings.presets.detect') }, ...KINDS.map((k) => ({ value: k, label: kindLabel(k) }))]} onchange={(v) => (importKind = v)} />
          </label>
        {/if}
        <button type="button" data-setting="presets.import" onclick={() => fileInput?.click()}>{t('settings.presets.importFile')}</button>
      </div>
      {#if presets.length > 8}<input type="search" placeholder={t('settings.presets.search')} aria-label={t('settings.presets.search')} bind:value={query} />{/if}
      {#each lists as l (l.title)}
        <h2>{l.title}</h2>
        {#each l.groups as g (g.section)}
          {#if g.section}<h3 class="group">{g.section}</h3>{/if}
          <ul class="list" aria-label={g.section ? `${l.title}, ${g.section}` : l.title}>
            {#each g.items as p (p.id)}
              <li data-preset={p.id} class={{ on: p.id === active }}>
                <button type="button" class="link grow" onclick={() => void show(p.id)}>{p.name}</button>
                {#if !l.own}<span class="muted small">{kindLabel(p.kind)}</span>{/if}
                {#if p.id === active}<span class="tag">{t('settings.presets.inUse')}</span>{/if}
                <span class="acts">
                  {#if l.own}<IconButton icon="copy" label={t('settings.presets.copyNamed', { name: p.name })} onclick={() => void create(p)} />{/if}
                  <IconButton icon="edit" label={t('settings.presets.renameNamed', { name: p.name })} onclick={() => void rename(p)} />
                  <IconButton icon="trash" label={t('settings.presets.deleteNamed', { name: p.name })} onclick={() => void remove(p)} />
                </span>
              </li>
            {/each}
          </ul>
        {:else}
          <p class="muted">{t('settings.presets.noMatch', { query })}</p>
        {/each}
      {:else}
        <p class="muted">{t('settings.presets.empty')}</p>
      {/each}
    {/if}
    <input bind:this={fileInput} class="hidden" type="file" accept=".json,application/json" data-testid="preset-file" onchange={(e) => importFile(e.currentTarget.files?.[0])} />
  </section>

  {#if detail}
    <section class="head">
      <h2 bind:this={heading} tabindex="-1">{detail.name} <span class="muted small">{kindLabel(detail.kind)}</span>{#if detail.id === active}{' '}<span class="tag">{t('settings.presets.inUse')}</span>{/if}</h2>
      <div class="row">
        <label class="in">
          <span class="small">{t('settings.presets.section')}</span>
          <input list="preset-sections" value={detail.section} title={t('settings.presets.sectionHelp')} onchange={(e) => setSection(e.currentTarget.value)} />
          <datalist id="preset-sections">{#each sections as s (s)}<option value={s}></option>{/each}</datalist>
        </label>
        {#if REPLY_KINDS.includes(detail.kind)}
          <button type="button" onclick={(e) => editElsewhere('replies', e)}>{t('settings.presets.editValues')}</button>
          {#if detail.kind !== 'chat_completion'}<button type="button" onclick={(e) => editElsewhere('prompt', e)}>{t('settings.presets.editPrompt')}</button>{/if}
        {/if}
        {#if detail.kind !== 'generation' && app.stEnabled}<a class="button" href={`/api/presets/${detail.id}/export`} download>{t('settings.presets.export')}</a>{/if}
        {#if isOwn}<a class="button" href={`/api/presets/${detail.id}/export`} download>{t('settings.presets.exportOwn')}</a>{/if}
      </div>
    </section>

    {#if conflict}
      <div class="notice" role="alert">
        <p>{t('settings.presets.conflict')}</p>
        <div class="row">
          <button onclick={keepMine}>{t('settings.presets.keepMine')}</button>
          <button onclick={() => (conflict = null)}>{t('settings.presets.takeTheirs')}</button>
        </div>
      </div>
    {/if}

    {#if isChat || isOwn}
      <section data-setting={isOwn ? 'presets.prompts presets.tools' : 'presets.prompts'}>
        <h3>{isOwn ? t('settings.presets.tools.title') : t('settings.presets.prompts.title')}</h3>
        {#if isOwn}<p class="muted small">{t('settings.presets.tools.help')}</p>{/if}
        {#if rows.length || !isOwn}<p class="muted small">{t('settings.presets.prompts.help')}</p>{/if}
        <ul class={['prompts', { dragging: drag.now !== null }]}>
          {#each rows as r, i (rowKey(r))}
            {#if !hidden.has(i)}
              <li
                data-row={i}
                class={[r.kind, { off: r.kind === 'entry' && !r.item.enabled, dropBefore: drag.now?.over === i, dropAfter: drag.now?.over === rows.length && i === rows.length - 1 }]}
                data-testid={r.kind === 'section' ? 'prompt-section' : 'prompt-entry'}
              >
                <button
                  type="button"
                  class="handle"
                  aria-label={t('settings.presets.prompts.drag')}
                  title={t('settings.presets.prompts.drag')}
                  {...drag.handle(i)}><Icon name="grip" /></button>
                {#if r.kind === 'section'}
                  {@render sectionRow(r.section, i, members(rows, i))}
                {:else}
                  <input type="checkbox" aria-label={t('settings.presets.prompts.enabled', { name: entryName(r.item.identifier) })} checked={r.item.enabled} onchange={(e) => toggleEntry(i, e.currentTarget.checked)} />
                  <button type="button" class="link grow" aria-expanded={openEntry === r.item.identifier} aria-label={t('settings.presets.prompts.edit', { name: entryName(r.item.identifier) })} onclick={() => (openEntry = openEntry === r.item.identifier ? null : r.item.identifier)}>{entryName(r.item.identifier)}</button>
                {/if}
                {#if r.kind === 'entry' && toolOf(detail ? promptEntry(detail.data, r.item.identifier) : undefined)}
                  <IconButton icon="trash" label={t('settings.presets.tools.remove', { name: entryName(r.item.identifier) })} onclick={() => removeTool(r.item.identifier)} />
                {/if}
                <IconButton icon="up" label={t('settings.presets.prompts.up')} disabled={stepTarget(rows, i, -1) === i || i === 0} onclick={() => step(i, -1)} />
                <IconButton icon="down" label={t('settings.presets.prompts.down')} disabled={stepTarget(rows, i, 1) === i || block(rows, i)[1] >= rows.length} onclick={() => step(i, 1)} />
                {#if r.kind === 'entry' && openEntry === r.item.identifier}
                  {@render entryEditor(detail ? promptEntry(detail.data, r.item.identifier) : undefined)}
                {/if}
              </li>
            {/if}
          {/each}
        </ul>
        <div class="row">
          {#if isOwn}
            <div class="add">
              <Select value="" options={[{ value: '', label: t('settings.presets.tools.add'), disabled: true }, ...TYPES.map((x) => ({ value: x, label: tDynamic(TOOL_TEXT[x].title) ?? x }))]} label={t('settings.presets.tools.add')} onchange={(v) => addTool(v as ToolEntryType)} />
            </div>
          {/if}
          <button type="button" onclick={addSection}>{t('settings.presets.prompts.addSection')}</button>
        </div>
      </section>
    {/if}

    {#if detail.kind !== 'generation'}
      <section>
        <h3>{t('settings.presets.fieldsTitle')}</h3>
        {#if fields.length + removed.length === 0}
          <p class="muted">{t('settings.presets.noFields')}</p>
        {:else}
          <p class="muted small">{t('settings.presets.fieldsHelp')}</p>
          <div class="grid">
            {#each fields as [k, v] (k)}
              <label class={{ wide: typeof v === 'string' && (v.length > 60 || v.includes('\n')) }}>
                <span class="small mono">{k}</span>
                {#if typeof v === 'boolean'}
                  <input type="checkbox" checked={v} onchange={(e) => setField(k, e.currentTarget.checked)} />
                {:else if typeof v === 'number'}
                  <input type="number" step="any" value={v} onchange={(e) => setNumber(k, e.currentTarget)} />
                {:else if v.length > 60 || v.includes('\n')}
                  <ExpandBox label={k}><textarea rows="3" value={v} onchange={(e) => setField(k, e.currentTarget.value)}></textarea></ExpandBox>
                {:else}
                  <input value={v} onchange={(e) => setField(k, e.currentTarget.value)} />
                {/if}
              </label>
            {/each}
            {#each removed as k (k)}
              <label>
                <span class="small mono">{k}</span>
                <input type="number" step="any" value="" onchange={(e) => setNumber(k, e.currentTarget)} />
              </label>
            {/each}
          </div>
        {/if}
      </section>
    {/if}
  {/if}
</div>

<style>
  .presets { padding: 16px; max-width: 820px; display: grid; grid-template-columns: minmax(0, 1fr); gap: 16px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: var(--text-4xl); }
  h2 { margin: 0; font-size: var(--text-xl); }
  h3 { margin: 0 0 4px; font-size: var(--text-lg); }
  p { margin: 0; }
  section { display: grid; gap: 8px; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: end; }
  .grow { flex: 1; min-width: 0; }
  .group { margin: 4px 0 0; font-size: var(--text-md); }
  .list { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: minmax(0, 1fr); gap: 4px; }
  .list li { display: flex; flex-wrap: wrap; align-items: center; gap: 2px 8px; padding: 2px 6px 2px 12px; background: var(--panel); border-radius: var(--radius-md); }
  .list li.on { outline: 1px solid var(--accent); }
  .list .link { min-width: 120px; min-height: 40px; }
  .acts { display: flex; }
  .tag { font-size: var(--text-xs); font-weight: 400; padding: 1px 6px; border-radius: var(--radius-sm); background: var(--accent); color: var(--bg); }
  h2:focus-visible { outline: none; }
  label { display: grid; gap: 3px; }
  .kind :global(.select) { min-width: 150px; }
  .in { flex: 1 1 200px; min-width: 0; }
  .in input { width: 100%; box-sizing: border-box; }
  .add { min-width: 220px; }
  .hidden { display: none; }
  .small { font-size: var(--text-sm); }
  .mono { font-family: var(--mono); }
  .button { display: inline-flex; align-items: center; padding: 6px 12px; border: 1px solid var(--border); border-radius: var(--radius-md); color: var(--text); text-decoration: none; }
  .notice { border: 1px solid var(--accent); border-radius: var(--radius-md); padding: 8px 10px; display: grid; gap: 6px; }
  .prompts { list-style: none; margin: 0; padding: 0; display: grid; gap: 3px; }
  .prompts li { display: flex; flex-wrap: wrap; align-items: center; gap: 4px; background: var(--panel); border-radius: var(--radius-md); padding: 2px 6px; position: relative; }
  .prompts li.section { background: var(--panel-2); margin-top: 6px; font-weight: 600; }
  .prompts li.entry { margin-left: 14px; }
  .prompts li.off .link { color: var(--muted); text-decoration: line-through; }
  .prompts li.dropBefore::before, .prompts li.dropAfter::after { content: ''; position: absolute; left: 0; right: 0; height: 2px; background: var(--accent); }
  .prompts li.dropBefore::before { top: -3px; }
  .prompts li.dropAfter::after { bottom: -3px; }
  .dragging { user-select: none; }
  .handle { touch-action: none; cursor: grab; background: none; border: 0; color: var(--muted); min-width: 36px; min-height: 36px; display: inline-flex; align-items: center; justify-content: center; }
  .fold { background: none; border: 0; color: var(--muted); min-width: 32px; min-height: 36px; display: inline-flex; align-items: center; justify-content: center; }
  .fold :global(svg) { transition: transform 0.15s; }
  .fold.open :global(svg) { transform: rotate(90deg); }
  .sname { font-weight: 600; background: transparent; border: 1px solid transparent; }
  .sname:focus { border-color: var(--field-border); }
  .link { background: none; border: none; color: var(--text); padding: 6px 0; cursor: pointer; font: inherit; text-align: left; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .entry { flex-basis: 100%; display: grid; gap: 6px; padding: 4px 4px 8px 40px; }
  .entry textarea, .grid textarea { width: 100%; box-sizing: border-box; font-family: inherit; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(220px, 1fr)); gap: 10px; }
  .grid .wide { grid-column: 1 / -1; }
  input[type='checkbox'] { width: 20px; height: 20px; }
</style>
