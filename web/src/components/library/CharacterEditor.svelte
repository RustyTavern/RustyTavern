<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The character editor (LIB-04). Saving sends only the fields that
     changed, with the revision they were based on; every save is a new card
     version and older ones can be restored. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, http, newOpId, qs } from '../../lib/api/http';
  import type { CharacterView, EditCharacter, RestoreVersion, Rev, TrashTarget } from '../../lib/api/types';
  import { REASONS, patch, rebase, revert, strings, text, type Fields } from '../../lib/library/editor';
  import { avatarUrl, library } from '../../lib/library/library.svelte';
  import { loreFocus } from '../../lib/library/loreFocus.svelte';
  import LorebookEditor from './LorebookEditor.svelte';
  import LorebookLinks from './LorebookLinks.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import TagPicker from './TagPicker.svelte';
  import UpdatesPanel from './UpdatesPanel.svelte';

  let { id, active = true }: { id: number; active?: boolean } = $props();

  let view = $state<CharacterView | null>(null);
  let base = $state<Fields>({});
  let draft = $state<Fields>({});
  let error = $state('');
  let saving = $state(false);
  let conflicts = $state<string[]>([]);
  let extText = $state('');
  let extError = $state('');
  let fileInput: HTMLInputElement | undefined = $state();
  let loreOpen = $state(false);
  let linksOpen = $state(false);
  /** The lorebook entry a reply's lore list asked to see (PRM-08). */
  let loreEntry = $state<{ index: number } | null>(null);

  // This editor stays alive while hidden, so a request can arrive at any time.
  $effect(() => {
    const want = loreFocus.card;
    if (!want || want.id !== id) return;
    loreFocus.card = null;
    loreOpen = true;
    loreEntry = { index: Number(want.entry) };
  });

  const changes = $derived(patch(base, draft));
  const dirty = $derived(Object.keys(changes).length > 0);
  const entry = $derived(library.byId(id));
  // Someone saved this character elsewhere since it was loaded here.
  const stale = $derived(!!view && !!entry && entry.rev > view.rev);

  const LABELS: Record<string, string> = {
    name: 'Name',
    description: 'Description',
    personality: 'Personality',
    scenario: 'Scenario',
    first_mes: 'First message',
    alternate_greetings: 'Other greetings',
    mes_example: 'Example messages',
    system_prompt: 'System prompt',
    post_history_instructions: 'Instructions after the chat',
    creator_notes: 'Creator notes',
    creator: 'Creator',
    character_version: 'Version',
    tags: 'Card tags',
    character_book: 'Lorebook',
    extensions: 'Extensions',
  };

  onMount(() => {
    void library.ensure().catch(() => undefined);
    void load();
    // Closing this tab with unsaved changes asks first; switching tabs keeps them.
    return app.guards.add(`character:${id}`, {
      dirty: () => dirty || !!extError,
      save: async () => {
        await save();
        return !dirty && !conflicts.length;
      },
      discard,
      what: () => text(draft, 'name') || 'This character',
    });
  });

  async function fetchView(): Promise<CharacterView> {
    return http.get<CharacterView>(`/api/characters/${id}`);
  }

  function take(v: CharacterView, fields: Fields) {
    view = v;
    // `v` may be the reactive `view` itself (Discard), which structuredClone refuses.
    base = $state.snapshot(v.fields) as Fields;
    draft = fields;
    extText = JSON.stringify(fields.extensions ?? {}, null, 2);
    extError = '';
  }

  async function load() {
    try {
      const v = await fetchView();
      take(v, structuredClone(v.fields));
      error = '';
    } catch (e) {
      error = errText(e);
    }
  }

  /** Takes the server's current version and keeps the user's unsaved changes on top. */
  async function catchUp(): Promise<string[]> {
    const v = await fetchView();
    const r = rebase(base, draft, v.fields);
    take(v, r.draft);
    return r.conflicts;
  }

  // Saved elsewhere: take that version and keep any unsaved edits on top,
  // never replacing what the user is typing.
  let catchingUp = false;
  $effect(() => {
    if (!stale || saving || catchingUp) return;
    catchingUp = true;
    catchUp()
      .then((found) => {
        if (found.length) conflicts = found;
      })
      .catch(() => undefined)
      .finally(() => (catchingUp = false));
  });

  async function save(again = true) {
    if (!view || !dirty || saving) return;
    if (extError) {
      app.toast('Fix the extensions JSON first.', 'error');
      return;
    }
    saving = true;
    const before = $state.snapshot(base) as Fields;
    const sent = $state.snapshot(changes) as Fields;
    const body: EditCharacter = { op_id: newOpId(), base_rev: view.rev, fields: sent as EditCharacter['fields'] };
    try {
      await http.post<Rev>(`/api/characters/${id}/update`, body);
      const v = await fetchView();
      take(v, structuredClone(v.fields));
      conflicts = [];
      void library.refresh(id);
      app.toast('Saved.', 'info', { label: 'Undo', run: () => void undoSave(before, sent) });
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') {
        const found = await catchUp().catch(() => null);
        saving = false;
        if (found === null) app.toast('This character changed elsewhere and could not be reloaded. Reload the page.', 'error');
        else if (found.length) conflicts = found;
        else if (again) await save(false);
        return;
      }
      app.toast(errText(e), 'error');
    } finally {
      saving = false;
    }
  }

  /** Puts the fields of a save back as they were, as a new version. */
  async function undoSave(before: Fields, sent: Fields) {
    if (!view) return;
    const body: EditCharacter = { op_id: newOpId(), base_rev: view.rev, fields: revert(before, sent) as EditCharacter['fields'] };
    try {
      await http.post<Rev>(`/api/characters/${id}/update`, body);
      // Unsaved edits made since stay on top.
      const c = await catchUp();
      if (c.length) conflicts = c;
      void library.refresh(id);
      app.toast('Undone. Both versions are in the history.');
    } catch (e) {
      app.toast(
        e instanceof ApiError && e.code === 'conflict'
          ? 'This character changed again since, so the save was not undone. Restore an older version from Versions instead.'
          : errText(e),
        'error',
      );
    }
  }

  function takeTheirs() {
    for (const k of conflicts) {
      if (k in base) draft[k] = $state.snapshot(base[k]);
      else delete draft[k];
    }
    extText = JSON.stringify(draft.extensions ?? {}, null, 2);
    conflicts = [];
  }

  function discard() {
    if (!view) return;
    take(view, $state.snapshot(view.fields) as Fields);
    conflicts = [];
  }

  function setText(k: string, v: string) {
    if (v === '' && !(k in base)) delete draft[k];
    else draft[k] = v;
  }

  function setExtensions(s: string) {
    extText = s;
    try {
      const v = JSON.parse(s || '{}');
      if (!v || typeof v !== 'object' || Array.isArray(v)) throw new Error('not an object');
      draft.extensions = v;
      extError = '';
    } catch {
      extError = 'This is not a JSON object yet. Changes here are not saved until it is.';
    }
  }

  const greetings = $derived(strings(draft.alternate_greetings));

  function setGreeting(i: number, v: string) {
    const g = [...greetings];
    g[i] = v;
    draft.alternate_greetings = g;
  }

  function addGreeting() {
    draft.alternate_greetings = [...greetings, ''];
  }

  function removeGreeting(i: number) {
    const gone = greetings[i] ?? '';
    draft.alternate_greetings = greetings.filter((_, j) => j !== i);
    if (!gone.trim()) return;
    app.toast(`Greeting ${i + 2} removed.`, 'info', {
      label: 'Undo',
      run: () => {
        const g = [...greetings];
        g.splice(Math.min(i, g.length), 0, gone);
        draft.alternate_greetings = g;
      },
    });
  }

  async function upload(e: Event) {
    const file = (e.currentTarget as HTMLInputElement).files?.[0];
    (e.currentTarget as HTMLInputElement).value = '';
    if (!file || !view) return;
    try {
      await http.upload<Rev>(`/api/characters/${id}/image` + qs({ op_id: newOpId(), base_rev: view.rev }), file);
    } catch (err) {
      if (!(err instanceof ApiError && err.code === 'conflict')) {
        app.toast(errText(err), 'error');
        return;
      }
      // Saved elsewhere meanwhile: catch up, then try once more.
      try {
        await catchUp();
        await http.upload<Rev>(`/api/characters/${id}/image` + qs({ op_id: newOpId(), base_rev: view!.rev }), file);
      } catch (err2) {
        app.toast(errText(err2), 'error');
        return;
      }
    }
    await catchUp();
    void library.refresh(id);
  }

  async function restore(versionId: number) {
    if (!view) return;
    if (dirty && !confirm('Restoring throws away your unsaved changes here. Continue?')) return;
    const body: RestoreVersion = { op_id: newOpId(), base_rev: view.rev, version_id: versionId };
    try {
      await http.post<Rev>(`/api/characters/${id}/restore`, body);
      await load();
      void library.refresh(id);
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') await load();
      app.toast(errText(e), 'error');
    }
  }

  async function startChat() {
    if (!entry) return;
    try {
      const chatId = await library.startChat(entry);
      await app.loadChats();
      app.open({ kind: 'chat', id: chatId });
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  const SITES: Record<string, string> = { botbooru: 'Botbooru', chub: 'Chub', risu: 'RisuRealm', url: 'Link' };
  const followDefault = $derived(app.userSettings['library.follow_latest']?.value === true);

  /** Whether chats that start now pin this version or follow the latest card. */
  async function setFollow(v: string) {
    if (!view) return;
    const policy = v === 'pin' || v === 'latest' ? v : null;
    try {
      await http.post(`/api/characters/${id}/follow`, { op_id: newOpId(), base_rev: view.rev, policy });
      await catchUp();
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') await catchUp();
      app.toast(errText(e), 'error');
    }
  }

  // After an update is taken the card changed here; keep unsaved edits on top.
  async function catchUp_() {
    const c = await catchUp();
    if (c.length) conflicts = c;
  }

  async function trash() {
    const name = text(base, 'name') || 'this character';
    if (!confirm(`Move ${name} to the trash? Chats with them stay, and you can restore it from the trash.`)) return;
    if (!view) return;
    const body: TrashTarget = { op_id: newOpId(), kind: 'character', id, base_rev: view.rev };
    try {
      await http.post('/api/trash/delete', body);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  function when(secs: number): string {
    return new Date(secs * 1000).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' });
  }

  function onkey(e: KeyboardEvent) {
    // Hidden editor tabs stay mounted; only the one on screen saves.
    if (active && (e.ctrlKey || e.metaKey) && e.key === 's') {
      e.preventDefault();
      void save();
    }
  }
</script>

{#snippet area(k: string, rows: number, hint = '')}
  <label class="field">
    <span>{LABELS[k]}{#if k in changes}<em class="changed"> changed</em>{/if}</span>
    {#if hint}<small class="muted">{hint}</small>{/if}
    <textarea {rows} value={text(draft, k)} oninput={(e) => setText(k, e.currentTarget.value)}></textarea>
  </label>
{/snippet}

{#snippet line(k: string)}
  <label class="field">
    <span>{LABELS[k]}{#if k in changes}<em class="changed"> changed</em>{/if}</span>
    <input value={text(draft, k)} oninput={(e) => setText(k, e.currentTarget.value)} />
  </label>
{/snippet}

<svelte:window onkeydown={onkey} />

{#if error}
  <p class="error pad">{error} <button onclick={load}>Try again</button></p>
{:else if !view}
  <p class="muted pad">Loading…</p>
{:else}
  <div class="editor">
    <div class="bar">
      <strong class="title">{text(draft, 'name') || 'Unnamed'}</strong>
      {#if dirty}<span class="muted small">{Object.keys(changes).length} unsaved {Object.keys(changes).length === 1 ? 'change' : 'changes'}</span>{/if}
      <span class="grow"></span>
      {#if dirty}<button onclick={discard} disabled={saving}>Discard</button>{/if}
      <button class="primary" onclick={() => save()} disabled={!dirty || saving || !!extError} title="Ctrl+S">{saving ? 'Saving…' : 'Save'}</button>
    </div>

    {#if conflicts.length}
      <div class="notice" role="alert">
        <p>
          {conflicts.map((k) => LABELS[k] ?? k).join(', ')}
          {conflicts.length === 1 ? 'was' : 'were'} also changed on another device. Your text is shown here; Save keeps yours, or take the other version.
        </p>
        <button onclick={takeTheirs}>Take the other version</button>
      </div>
    {/if}

    <div class="top">
      <div class="avatar">
        {#if avatarUrl(view.image, 'medium')}
          <img src={avatarUrl(view.image, 'medium')} alt="" />
        {:else}
          <div class="ph" aria-hidden="true">{(text(draft, 'name') || '?').slice(0, 1)}</div>
        {/if}
        <input bind:this={fileInput} type="file" accept="image/png,image/jpeg,image/gif,image/webp" hidden onchange={upload} />
        <button onclick={() => fileInput?.click()}>Change image</button>
      </div>
      <div class="meta">
        {@render line('name')}
        <div class="two">
          {@render line('creator')}
          {@render line('character_version')}
        </div>
        <div class="field">
          <span>Library tags</span>
          <TagPicker characterId={id} />
        </div>
        {#if view?.source}
          <p class="source">
            From <a href={view.source.url} target="_blank" rel="noopener noreferrer">{SITES[view.source.kind] ?? view.source.kind}</a>
            {#if view.source.broken_since}<span class="broken" title={view.source.last_error ?? ''}>link broken since {when(view.source.broken_since)}</span>{/if}
          </p>
        {/if}
        <label class="field">
          <span>Chats use</span>
          <select value={view?.follow_policy ?? ''} onchange={(e) => setFollow(e.currentTarget.value)} aria-label="Card version chats use">
            <option value="">Your default ({followDefault ? 'always the newest card' : 'the card as it was when the chat started'})</option>
            <option value="pin">The card as it was when the chat started</option>
            <option value="latest">Always the newest card</option>
          </select>
        </label>
        <div class="actions">
          <button onclick={startChat} disabled={!entry}>Start a chat</button>
          <button aria-pressed={entry?.favorite} onclick={() => entry && library.setFavorite(entry, !entry.favorite).catch((e) => app.toast(errText(e), 'error'))}>
            {entry?.favorite ? '★ Favorite' : '☆ Favorite'}
          </button>
          <a class="button" href={`/api/characters/${id}/export?format=png`} download>Export PNG</a>
          <a class="button" href={`/api/characters/${id}/export?format=json`} download>Export JSON</a>
          <button class="danger" onclick={trash}>Move to trash</button>
        </div>
      </div>
    </div>

    {#if view.source || library.updates.has(id)}<UpdatesPanel {id} {view} onchanged={catchUp_} />{/if}

    {@render area('description', 8)}
    {@render area('personality', 3)}
    {@render area('scenario', 3)}
    {@render area('first_mes', 6)}

    <div class="field">
      <span>{LABELS.alternate_greetings}{#if 'alternate_greetings' in changes}<em class="changed"> changed</em>{/if}</span>
      {#each greetings as g, i (i)}
        <div class="greeting">
          <textarea rows="3" value={g} oninput={(e) => setGreeting(i, e.currentTarget.value)} aria-label="Greeting {i + 2}"></textarea>
          <button class="icon" onclick={() => removeGreeting(i)} aria-label="Remove greeting {i + 2}">✕</button>
        </div>
      {/each}
      <button class="add" onclick={addGreeting}>Add a greeting</button>
    </div>

    {@render area('mes_example', 6, 'Start each example with <START>.')}

    <details>
      <summary>Prompt overrides</summary>
      {@render area('system_prompt', 4, 'Replaces the main prompt when the preset allows it. {{original}} keeps the preset text.')}
      {@render area('post_history_instructions', 3, 'Sent after the chat history.')}
    </details>

    <details bind:open={loreOpen}>
      <summary>Lorebook{#if 'character_book' in changes}<em class="changed"> changed</em>{/if}</summary>
      <LorebookEditor value={draft.character_book} focus={loreEntry} onchange={(b) => (b === undefined ? delete draft.character_book : (draft.character_book = b))} />
    </details>

    <details bind:open={linksOpen}>
      <summary>{t('lorebooks.attached')}</summary>
      {#if linksOpen}<LorebookLinks kind="character" {id} />{/if}
    </details>

    <details>
      <summary>Notes and card tags</summary>
      {@render area('creator_notes', 4, 'For people reading the card; never sent to the model.')}
      <label class="field">
        <span>{LABELS.tags}{#if 'tags' in changes}<em class="changed"> changed</em>{/if}</span>
        <small class="muted">Tags stored in the card file, comma separated. Library tags above are yours.</small>
        <input
          value={strings(draft.tags).join(', ')}
          onchange={(e) => {
            const v = e.currentTarget.value.split(',').map((x) => x.trim()).filter(Boolean);
            if (v.length || 'tags' in base) draft.tags = v;
            else delete draft.tags;
          }}
        />
      </label>
    </details>

    <details>
      <summary>Extensions (JSON){#if 'extensions' in changes}<em class="changed"> changed</em>{/if}</summary>
      <label class="field">
        <small class="muted">Data other apps keep in the card. Edit with care.</small>
        <textarea rows="8" class="mono" value={extText} oninput={(e) => setExtensions(e.currentTarget.value)} aria-label="Extensions JSON"></textarea>
        {#if extError}<small class="error">{extError}</small>{/if}
      </label>
    </details>

    <details>
      <summary>Versions ({view.versions.length})</summary>
      <ul class="versions">
        {#each view.versions as v (v.id)}
          <li>
            <span>{when(v.created_at)}</span>
            <span class="muted">{REASONS[v.reason] ?? v.reason}{v.name !== text(base, 'name') ? ` · ${v.name}` : ''}</span>
            <span class="grow"></span>
            {#if v.id === view.version_id}
              <span class="muted small">current</span>
            {:else}
              <a class="button" href={`/api/characters/${id}/export` + qs({ format: 'png', version: v.id })} download>Export</a>
              <button onclick={() => restore(v.id)}>Restore</button>
            {/if}
          </li>
        {/each}
      </ul>
    </details>
  </div>
{/if}

<style>
  .source { margin: 0; font-size: 13px; }
  .broken { color: var(--danger); margin-left: 6px; font-size: 12px; }
  .pad { padding: 16px; }
  .editor { display: grid; gap: 12px; padding: 0 12px 24px; max-width: 900px; margin: 0 auto; }
  .bar { position: sticky; top: 0; z-index: 2; display: flex; gap: 8px; align-items: center; padding: 8px 0; background: var(--bg); border-bottom: 1px solid var(--border); flex-wrap: wrap; }
  .title { font-size: 16px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 50%; }
  .grow { flex: 1; }
  .small { font-size: 12px; }
  .notice { background: var(--bg-2); border: 1px solid var(--accent); border-radius: 8px; padding: 8px 10px; margin: 0; display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .notice p { margin: 0; flex: 1; }
  .top { display: flex; gap: 14px; flex-wrap: wrap; }
  .avatar { display: grid; gap: 6px; justify-items: center; }
  .avatar img, .ph { width: 160px; aspect-ratio: 2 / 3; object-fit: cover; border-radius: 10px; background: var(--bg-2); }
  .ph { display: grid; place-items: center; font-size: 48px; color: var(--muted); }
  .meta { flex: 1; min-width: 240px; display: grid; gap: 8px; align-content: start; }
  .two { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
  .actions { display: flex; gap: 6px; flex-wrap: wrap; }
  .field { display: grid; gap: 4px; }
  .field > span { font-weight: 600; font-size: 13px; }
  .changed { color: var(--accent); font-weight: normal; font-size: 12px; }
  textarea { width: 100%; resize: vertical; font: inherit; }
  .mono { font-family: ui-monospace, monospace; font-size: 12px; }
  .greeting { display: flex; gap: 6px; align-items: start; }
  .add { justify-self: start; }
  details { border: 1px solid var(--border); border-radius: 8px; padding: 6px 10px; }
  details[open] { display: grid; gap: 10px; padding-bottom: 10px; }
  summary { cursor: pointer; font-weight: 600; }
  .versions { list-style: none; margin: 0; padding: 0; display: grid; gap: 4px; }
  .versions li { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; font-size: 13px; }
  a.button { display: inline-block; padding: 4px 10px; border: 1px solid var(--border); border-radius: 6px; color: inherit; text-decoration: none; font-size: 13px; }
  .danger { color: var(--danger, #e06c6c); }
</style>
