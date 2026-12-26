<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Personas (CHAT-09): who you are in chats. The default one is used for
     new chats; a chat can pick another from its own menu. -->
<script lang="ts">
  import ExpandBox from '../ui/ExpandBox.svelte';
  import { askConfirm } from '../../lib/ui/dialog.svelte';
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, CSRF_HEADER, http, newOpId, qs, responseError } from '../../lib/api/http';
  import { t } from '../../lib/i18n/index.svelte';

  interface Persona {
    id: number;
    name: string;
    description: string;
    pronouns: string | null;
    avatar_hash: string | null;
    is_default: boolean;
    rev: number;
  }

  let list = $state<Persona[]>([]);
  let editing = $state<Persona | null>(null);
  let error = $state('');

  async function load() {
    try {
      list = await http.get<Persona[]>('/api/personas');
      const cur = editing ? list.find((p) => p.id === editing!.id) : undefined;
      editing = cur ? { ...cur } : null;
    } catch (e) {
      error = errText(e);
    }
  }
  onMount(load);

  function conflict(e: unknown): boolean {
    if (e instanceof ApiError && e.code === 'conflict') {
      app.toast(t('settings.personas.conflict'), 'info');
      load();
      return true;
    }
    return false;
  }

  async function create() {
    try {
      const made = await http.post<Partial<Persona>>('/api/personas', { op_id: newOpId(), name: t('settings.personas.newPersona'), description: '' });
      await load();
      const p = list.find((x) => x.id === made.id) ?? list[list.length - 1];
      editing = p ? { ...p } : null;
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function save() {
    if (!editing) return;
    const p = editing;
    if (!p.name.trim()) {
      app.toast(t('settings.personas.needsName'), 'error');
      return;
    }
    try {
      await http.post(`/api/personas/${p.id}/update`, {
        op_id: newOpId(),
        base_rev: p.rev,
        name: p.name.trim(),
        description: p.description,
        pronouns: p.pronouns?.trim() ? p.pronouns.trim() : null,
      });
      await load();
      app.toast(t('settings.personas.saved'));
    } catch (e) {
      if (!conflict(e)) app.toast(errText(e), 'error');
    }
  }

  async function makeDefault(p: Persona) {
    try {
      await http.post(`/api/personas/${p.id}/update`, { op_id: newOpId(), base_rev: p.rev, is_default: true });
      await load();
    } catch (e) {
      if (!conflict(e)) app.toast(errText(e), 'error');
    }
  }

  async function remove(p: Persona) {
    if (!await askConfirm(t('settings.personas.trashConfirm', { name: p.name }))) return;
    try {
      await http.post('/api/trash/delete', { op_id: newOpId(), kind: 'persona', id: p.id, base_rev: p.rev });
      if (editing?.id === p.id) editing = null;
      await load();
    } catch (e) {
      if (!conflict(e)) app.toast(errText(e), 'error');
    }
  }

  async function upload(p: Persona, file: File | undefined) {
    if (!file) return;
    try {
      const res = await fetch(`/api/personas/${p.id}/avatar` + qs({ op_id: newOpId(), base_rev: p.rev }), {
        method: 'POST',
        headers: { [CSRF_HEADER]: '1', 'content-type': file.type || 'application/octet-stream' },
        body: file,
        credentials: 'same-origin',
      });
      if (!res.ok) throw await responseError(res);
      await load();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }
</script>

<div class="pp">
  <h1>{t('settings.index.page.personas')}</h1>
  <p class="muted">{t('settings.personas.intro', { macro: '{{user}}' })}</p>
  {#if error}<p class="error">{error}</p>{/if}

  <ul data-setting="personas.default">
    {#each list as p (p.id)}
      <li class={{ on: editing?.id === p.id }}>
        {#if p.avatar_hash}
          <img src={`/api/images/${p.avatar_hash}/small`} alt="" width="40" height="40" loading="lazy" />
        {:else}
          <span class="ph">{p.name.slice(0, 1).toUpperCase()}</span>
        {/if}
        <button class="link" onclick={() => (editing = { ...p })}>
          {p.name}{#if p.pronouns}<span class="muted small">{t('settings.personas.pronounsShown', { pronouns: p.pronouns })}</span>{/if}
        </button>
        {#if p.is_default}<span class="tag">{t('settings.personas.default')}</span>{/if}
        <span class="grow"></span>
        {#if !p.is_default}<button onclick={() => makeDefault(p)}>{t('settings.personas.makeDefault')}</button>{/if}
        <button class="danger" onclick={() => remove(p)}>{t('common.action.delete')}</button>
      </li>
    {/each}
  </ul>
  <div data-setting="personas.add"><button onclick={create}>{t('settings.personas.add')}</button></div>

  {#if editing}
    <div class="editor">
      <label><span>{t('settings.personas.name')}</span><input bind:value={editing.name} maxlength="200" /></label>
      <label><span>{t('settings.personas.pronouns')}</span><input value={editing.pronouns ?? ''} oninput={(e) => editing && (editing.pronouns = e.currentTarget.value)} placeholder={t('settings.personas.pronounsPlaceholder')} maxlength="40" /></label>
      <label><span>{t('settings.personas.description')}</span><ExpandBox label={t('settings.personas.description')}><textarea rows="6" bind:value={editing.description}></textarea></ExpandBox></label>
      <label><span>{t('settings.personas.picture')}</span><input type="file" accept="image/png,image/jpeg,image/gif,image/webp" onchange={(e) => editing && upload(editing, e.currentTarget.files?.[0])} /></label>
      <div class="row">
        <button onclick={save}>{t('common.action.save')}</button>
        <button onclick={() => (editing = null)}>{t('common.action.close')}</button>
      </div>
    </div>
  {/if}
</div>

<style>
  .pp { padding: 16px; max-width: 720px; display: grid; gap: 14px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: var(--text-4xl); }
  p { margin: 0; }
  ul { list-style: none; padding: 0; margin: 0; display: grid; gap: 4px; }
  li { display: flex; gap: 10px; align-items: center; background: var(--panel); border-radius: var(--radius-md); padding: 6px 10px; flex-wrap: wrap; }
  li.on { outline: 1px solid var(--accent); }
  img, .ph { width: 40px; height: 40px; border-radius: 50%; object-fit: cover; flex: none; }
  .ph { display: grid; place-items: center; background: var(--panel-2); color: var(--muted); }
  .link { background: none; border: none; color: var(--text); padding: 0; cursor: pointer; font: inherit; text-align: left; }
  .grow { flex: 1; }
  .small { font-size: var(--text-sm); }
  .tag { font-size: var(--text-xs); padding: 1px 6px; border-radius: var(--radius-sm); background: var(--accent); color: var(--bg); }
  .editor { display: grid; gap: 8px; background: var(--panel); border-radius: var(--radius-md); padding: 10px; }
  .editor label { display: grid; gap: 3px; }
  .editor span { font-size: var(--text-md); }
  textarea { width: 100%; font-family: inherit; }
  .row { display: flex; gap: 8px; }
  .danger { color: var(--danger); }
</style>
