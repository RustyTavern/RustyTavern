<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Samplers, reply length and presets (GEN-05, SYS-17). A preset is a
     named settings scope; the active one applies between the connection and
     the character, so a chat can still override a single value. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import { ScopeSettings, num } from '../../lib/settings/scope.svelte';

  interface Preset {
    id: number;
    kind: string;
    name: string;
    rev: number;
    data: unknown;
  }

  /** Neutral sampler names; the server maps them for each backend. */
  const SAMPLERS: { key: string; label: string; hint: string; step: number }[] = [
    { key: 'temperature', label: 'Temperature', hint: 'Higher is more varied. 0.7 to 1.2 is common.', step: 0.01 },
    { key: 'min_p', label: 'Min P', hint: 'Drops tokens far less likely than the best one. 0.05 is common.', step: 0.01 },
    { key: 'top_p', label: 'Top P', hint: '1 turns it off.', step: 0.01 },
    { key: 'top_k', label: 'Top K', hint: '0 turns it off.', step: 1 },
    { key: 'typical_p', label: 'Typical P', hint: '1 turns it off.', step: 0.01 },
    { key: 'tfs', label: 'Tail free sampling', hint: '1 turns it off.', step: 0.01 },
    { key: 'top_a', label: 'Top A', hint: '0 turns it off.', step: 0.01 },
    { key: 'rep_pen', label: 'Repetition penalty', hint: '1 turns it off. 1.05 to 1.15 is common.', step: 0.01 },
    { key: 'rep_pen_range', label: 'Repetition penalty range', hint: 'Tokens looked back at.', step: 1 },
    { key: 'presence_penalty', label: 'Presence penalty', hint: '', step: 0.01 },
    { key: 'frequency_penalty', label: 'Frequency penalty', hint: '', step: 0.01 },
    { key: 'dry_multiplier', label: 'DRY multiplier', hint: '0 turns DRY off. 0.8 is common.', step: 0.01 },
    { key: 'dry_base', label: 'DRY base', hint: '', step: 0.01 },
    { key: 'dry_allowed_length', label: 'DRY allowed length', hint: '', step: 1 },
    { key: 'xtc_threshold', label: 'XTC threshold', hint: '', step: 0.01 },
    { key: 'xtc_probability', label: 'XTC probability', hint: '0 turns XTC off.', step: 0.01 },
    { key: 'mirostat', label: 'Mirostat mode', hint: '0 off, 1 or 2 on.', step: 1 },
    { key: 'mirostat_tau', label: 'Mirostat tau', hint: '', step: 0.01 },
    { key: 'mirostat_eta', label: 'Mirostat eta', hint: '', step: 0.01 },
    { key: 'seed', label: 'Seed', hint: 'Empty or -1 is random.', step: 1 },
  ];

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
    const name = newName.trim() || (copyFrom ? `${presets.find((p) => p.id === copyFrom)?.name} copy` : 'New preset');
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
    const name = prompt('New name for this preset', p.name)?.trim();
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
      app.toast(`"${p.name}" can now be used as a preset.`);
      edit(`preset:${p.id}`);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function remove(p: Preset) {
    if (!confirm(`Move "${p.name}" to the trash?`)) return;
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
    if (s === 'user') return 'Your defaults';
    const id = Number(s.split(':')[1]);
    return presets.find((p) => p.id === id)?.name ?? s;
  }
</script>

<div class="gen">
  <h1>Generation and presets</h1>
  <p class="muted">Values left empty use the backend's own default. A chat or character can still override a single value.</p>
  {#if error}<p class="error">{error}</p>{/if}

  <section>
    <h2>Active preset</h2>
    <select value={active ?? ''} onchange={(e) => app.setUserSetting('preset', e.currentTarget.value ? Number(e.currentTarget.value) : null)}>
      <option value="">None (your defaults only)</option>
      {#each [...ours, ...imported] as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
    </select>
  </section>

  <section>
    <h2>Presets</h2>
    <ul>
      <li class={{ on: editing === 'user' }}>
        <button class="link" onclick={() => edit('user')}>Your defaults</button>
      </li>
      {#each ours as p (p.id)}
        <li class={{ on: editing === `preset:${p.id}` }}>
          <button class="link" onclick={() => edit(`preset:${p.id}`)}>{p.name}</button>
          {#if active === p.id}<span class="tag">active</span>{/if}
          <span class="grow"></span>
          <button onclick={() => create(p.id)}>Copy</button>
          <button onclick={() => rename(p)}>Rename</button>
          <button class="danger" onclick={() => remove(p)}>Delete</button>
        </li>
      {/each}
      {#each imported as p (p.id)}
        <li class={{ on: editing === `preset:${p.id}` }}>
          <button class="link" onclick={() => edit(`preset:${p.id}`)}>{p.name}</button>
          <span class="muted small">from SillyTavern</span>
          <span class="grow"></span>
          <button onclick={() => adopt(p)} title="Copy its sampler values into this preset">Use values</button>
          <button class="danger" onclick={() => remove(p)}>Delete</button>
        </li>
      {/each}
    </ul>
    <form class="row" onsubmit={(e) => { e.preventDefault(); create(); }}>
      <input placeholder="New preset name" bind:value={newName} maxlength="200" />
      <button type="submit">Add preset</button>
    </form>
  </section>

  <section>
    <h2>Editing: {label(editing)}</h2>
    {#if !scope.loaded}
      <p class="muted">Loading…</p>
    {:else}
      <div class="grid">
        <label>
          <span>Reply length (tokens)</span>
          <input type="number" min="1" max="16384" value={scope.get<number | string>('max_tokens', '')} placeholder="300" onchange={(e) => setNumber('max_tokens', e.currentTarget.value)} />
        </label>
        <label>
          <span>Context size (tokens)</span>
          <input type="number" min="256" max="1048576" value={scope.get<number | string>('context_length', '')} placeholder="from the backend" onchange={(e) => setNumber('context_length', e.currentTarget.value)} />
        </label>
      </div>
      <h3>Samplers</h3>
      <div class="grid">
        {#each SAMPLERS as s (s.key)}
          <label title={s.hint}>
            <span>{s.label}</span>
            <input type="number" step={s.step} value={sampler(s.key)} placeholder="default" onchange={(e) => setSampler(s.key, e.currentTarget.value)} />
            {#if s.hint}<small class="muted">{s.hint}</small>{/if}
          </label>
        {/each}
      </div>
      <h3>World Info</h3>
      <div class="grid">
        <label>
          <span>Scan depth (messages)</span>
          <input type="number" min="0" max="1000" value={scope.get<number | string>('lore_scan_depth', '')} placeholder="2" onchange={(e) => setNumber('lore_scan_depth', e.currentTarget.value)} />
        </label>
        <label>
          <span>Budget (tokens)</span>
          <input type="number" min="0" value={scope.get<number | string>('lore_budget', '')} placeholder="a quarter of the context" onchange={(e) => setNumber('lore_budget', e.currentTarget.value)} />
        </label>
      </div>
      {#if editing === 'user'}
        <h3>System prompt</h3>
        <textarea rows="4" value={scope.get<string>('system_prompt', '')} placeholder="Empty uses the card's own, then the built-in one." onchange={(e) => scope.set('system_prompt', e.currentTarget.value.trim() ? e.currentTarget.value : null)}></textarea>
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
