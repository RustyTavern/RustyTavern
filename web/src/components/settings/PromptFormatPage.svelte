<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Instruct formats (PRM-02), custom templates and macro variables
     (PRM-03). Formats are picked by name; "auto" follows the model. Custom
     templates live in the `instruct_templates` setting, one key, saved
     whole with its revision. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, qs } from '../../lib/api/http';
  import { ScopeSettings } from '../../lib/settings/scope.svelte';
  import { BACKEND_NAMES, isChatKind } from '../../lib/api/backends';
  import type { Connection } from '../../lib/api/types';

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

  const FIELDS: { key: keyof Format; label: string }[] = [
    { key: 'system_prefix', label: 'Before the system prompt' },
    { key: 'system_suffix', label: 'After the system prompt' },
    { key: 'user_prefix', label: 'Before your turns' },
    { key: 'user_suffix', label: 'After your turns' },
    { key: 'char_prefix', label: 'Before character turns' },
    { key: 'char_suffix', label: 'After character turns' },
  ];

  const user = new ScopeSettings('user');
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
  let connections = $state<Connection[]>([]);
  const replyConn = $derived(connections.find((c) => c.id === app.userSettings['connection']?.value));
  const chatConn = $derived(replyConn && isChatKind(replyConn.kind) ? replyConn : null);

  const loadConnections = () => void http.get<Connection[]>('/api/connections').then((l) => (connections = l)).catch(() => undefined);
  // Pages stay open in tabs: follow connection changes made elsewhere.
  $effect(() =>
    app.onAnyEvent((e) => {
      if (e.kind === 'connection') loadConnections();
    }),
  );

  onMount(() => {
    loadConnections();
    user.load();
    loadFormats();
    return user.follow();
  });

  /** A name for an adopted template that does not clash with a built-in
   *  format or a different template of yours. */
  function adoptName(f: Format): string {
    let name = f.name.trim() || 'imported';
    const taken = (n: string) => n === 'auto' || builtIn.some((b) => b.name === n) || (custom[n] && JSON.stringify(custom[n]) !== JSON.stringify({ ...f, name: n }));
    if (taken(name)) name = `${name} (imported)`;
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
      app.toast(`"${name}" is now in your templates and in use.`);
      return;
    }
    await user.set('instruct_format', value === 'auto' ? null : value);
  }

  const systemPrompt = $derived(user.get<string>('system_prompt', ''));

  async function pickSystemPrompt(id: string) {
    const p = systemPrompts.find((x) => String(x.preset_id) === id);
    if (p && (await user.set('system_prompt', p.content))) app.toast(`System prompt set from "${p.name}".`);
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
      app.toast('Pick a name that is not "auto" or a built-in format.', 'error');
      return;
    }
    const f: Format = { ...draft, name, stop: stopText.split('\n').map((s) => s).filter((s) => s.length > 0) };
    if (f.story !== undefined && f.story !== null && !f.story.trim()) f.story = null;
    if (await user.set('instruct_templates', { ...custom, [name]: f })) draft = null;
  }

  async function removeCustom(name: string) {
    if (!confirm(`Delete the template "${name}"?`)) return;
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
</script>

<div class="pf">
  <h1>Prompt format and variables</h1>

  <section>
    <h2>Instruct format</h2>
    <p class="muted">How turns are wrapped for the model. Auto picks one from the model name. A character or chat can choose its own.</p>
    {#if chatConn}
      <p class="note" role="note">
        Replies use <b>{chatConn.name}</b> ({BACKEND_NAMES[chatConn.kind]}), which takes the chat as messages, so the instruct format is not used.
        It applies again with a text-completion connection, and templates can still be edited below.
      </p>
    {/if}
    <select value={current} disabled={!!chatConn} onchange={(e) => pickFormat(e.currentTarget.value)}>
      <option value="auto">Auto (from the model name)</option>
      {#each builtIn as f (f.name)}<option value={f.name}>{f.name}</option>{/each}
      {#each Object.keys(custom) as n (n)}<option value={n}>{n} (yours)</option>{/each}
      {#if imported.length}
        <optgroup label="Imported from SillyTavern">
          {#each imported as x (x.preset_id)}<option value={`imported:${x.preset_id}`}>{x.format.name}{x.format.story ? ' (with story layout)' : ''}</option>{/each}
        </optgroup>
      {/if}
    </select>
    <form class="row" onsubmit={(e) => { e.preventDefault(); loadFormats(); }}>
      <input placeholder="Model name, to see what auto picks" bind:value={model} />
      <button type="submit">Check</button>
      <span class="muted">Auto uses: <b>{auto}</b></span>
    </form>
  </section>

  <section>
    <h2>Your templates</h2>
    {#if Object.keys(custom).length === 0}<p class="muted">None yet. Start from a built-in format and change what you need.</p>{/if}
    <ul>
      {#each Object.values(custom) as f (f.name)}
        <li>
          <span>{f.name}</span>
          <span class="grow"></span>
          <button onclick={() => startNew(f)}>Edit</button>
          <button class="danger" onclick={() => removeCustom(f.name)}>Delete</button>
        </li>
      {/each}
    </ul>
    <div class="row">
      <span class="muted">New from:</span>
      {#each builtIn as f (f.name)}<button onclick={() => startNew(f)}>{f.name}</button>{/each}
    </div>
    {#if draft}
      <div class="editor">
        <label><span>Name</span><input bind:value={draft.name} maxlength="60" /></label>
        {#each FIELDS as fld (fld.key)}
          <label><span>{fld.label}</span><textarea rows="2" bind:value={draft[fld.key] as string}></textarea></label>
        {/each}
        <label class="check"><input type="checkbox" bind:checked={draft.names} /> Put "Name:" in front of each turn</label>
        <label><span>Extra stop strings (one per line)</span><textarea rows="2" bind:value={stopText}></textarea></label>
        <label>
          <span>Story layout (optional)</span>
          <textarea rows="4" value={draft.story ?? ''} oninput={(e) => draft && (draft.story = e.currentTarget.value)} placeholder={'{{description}}\n{{personality}}\nScenario: {{scenario}}\n{{persona}}'}></textarea>
          <small class="muted">{'{{description}}, {{personality}}, {{scenario}}, {{persona}}, {{char}} and {{user}} are filled in. A line whose fields are all empty is left out.'}</small>
        </label>
        <div class="row">
          <button onclick={saveDraft}>Save template</button>
          <button onclick={() => (draft = null)}>Cancel</button>
        </div>
      </div>
    {/if}
  </section>

  {#if systemPrompts.length}
    <section>
      <h2>System prompt</h2>
      <p class="muted">Use one of your imported SillyTavern system prompts for every chat. A preset, character or chat can still set its own on the Generation page.</p>
      <select value="" onchange={(e) => { pickSystemPrompt(e.currentTarget.value); e.currentTarget.value = ''; }}>
        <option value="" disabled>Pick an imported system prompt ({systemPrompts.length})</option>
        {#each systemPrompts as p (p.preset_id)}<option value={String(p.preset_id)}>{p.name}</option>{/each}
      </select>
      {#if systemPrompt}<p class="muted current">Now: {systemPrompt.length > 160 ? systemPrompt.slice(0, 160) + '...' : systemPrompt}</p>{/if}
    </section>
  {/if}

  <section>
    <h2>Time zone</h2>
    <p class="muted">Used by {'{{time}}'}, {'{{date}}'} and {'{{weekday}}'}. This device is at {fmtOffset(browserOffset())}.</p>
    <div class="row">
      <span>Saved: <b>{utc === null ? 'not set (UTC)' : fmtOffset(utc)}</b></span>
      {#if utc !== browserOffset()}<button onclick={() => user.set('utc_offset_minutes', browserOffset())}>Use this device's</button>{/if}
    </div>
  </section>

  <section>
    <h2>Global variables</h2>
    <p class="muted">Shared by every chat through {'{{getglobalvar::name}}'} and {'{{setglobalvar::name::value}}'}.</p>
    {#if Object.keys(globals).length === 0}<p class="muted">None set.</p>{/if}
    <ul>
      {#each Object.entries(globals) as [k, v] (k)}
        <li>
          <code>{k}</code><span class="grow">{String(v)}</span>
          <button class="danger" onclick={() => removeGlobal(k)}>Remove</button>
        </li>
      {/each}
    </ul>
    <form class="row" onsubmit={addGlobal}>
      <input placeholder="name" bind:value={newVar} maxlength="100" />
      <input placeholder="value" bind:value={newVal} />
      <button type="submit">Set</button>
    </form>
  </section>
</div>

<style>
  .note { border-left: 3px solid var(--accent); padding: 4px 8px; background: var(--bg-2); border-radius: 4px; }
  .pf { padding: 16px; max-width: 760px; display: grid; gap: 18px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: 22px; }
  h2 { margin: 0 0 6px; font-size: 15px; }
  p { margin: 0; }
  section { display: grid; gap: 8px; }
  ul { list-style: none; padding: 0; margin: 0; display: grid; gap: 4px; }
  li { display: flex; gap: 10px; align-items: center; background: var(--panel); border-radius: 8px; padding: 6px 10px; flex-wrap: wrap; }
  .grow { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  .row input { flex: 1; min-width: 140px; }
  .editor { display: grid; gap: 8px; background: var(--panel); border-radius: 8px; padding: 10px; }
  .editor label { display: grid; gap: 3px; }
  .editor .check { display: flex; gap: 8px; align-items: center; }
  .editor span { font-size: 13px; }
  textarea { width: 100%; font-family: var(--mono); font-size: 13px; }
  small { font-size: 11px; }
  .danger { color: var(--danger); }
  .current { overflow-wrap: anywhere; white-space: pre-wrap; }
</style>
