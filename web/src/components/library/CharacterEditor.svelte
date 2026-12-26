<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The character editor (LIB-04). Saving sends only the fields that
     changed, with the revision they were based on; every save is a new card
     version and older ones can be restored. -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import ExpandBox from '../ui/ExpandBox.svelte';
  import { askConfirm } from '../../lib/ui/dialog.svelte';
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { t, type Key } from '../../lib/i18n/index.svelte';
  import { ApiError, http, newOpId, qs } from '../../lib/api/http';
  import type { CharacterView, EditCharacter, RestoreVersion, Rev, TrashTarget } from '../../lib/api/types';
  import { patch, reasonKey, rebase, revert, strings, text, type Fields } from '../../lib/library/editor';
  import { avatarUrl, library } from '../../lib/library/library.svelte';
  import { loreFocus } from '../../lib/library/loreFocus.svelte';
  import DialogueColor from './DialogueColor.svelte';
  import CharacterNote from './CharacterNote.svelte';
  import CollectionPicker from './CollectionPicker.svelte';
  import LorebookEditor from './LorebookEditor.svelte';
  import LorebookLinks from './LorebookLinks.svelte';
  import ReviewPanel from './ReviewPanel.svelte';
  import TagPicker from './TagPicker.svelte';
  import UpdatesPanel from './UpdatesPanel.svelte';

  let { id, active = true }: { id: number; active?: boolean } = $props();

  let view = $state<CharacterView | null>(null);
  let base = $state<Fields>({});
  let draft = $state<Fields>({});
  let error = $state('');
  let saving = $state(false);
  // The private note is saved with the card's Save button but on its own.
  let note = $state<ReturnType<typeof CharacterNote>>();
  let noteDirty = $state(false);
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

  const LABELS = {
    name: 'library.editor.field.name',
    description: 'library.editor.field.description',
    personality: 'library.editor.field.personality',
    scenario: 'library.editor.field.scenario',
    first_mes: 'library.editor.field.firstMes',
    alternate_greetings: 'library.editor.field.alternateGreetings',
    mes_example: 'library.editor.field.mesExample',
    system_prompt: 'library.editor.field.systemPrompt',
    post_history_instructions: 'library.editor.field.postHistoryInstructions',
    creator_notes: 'library.editor.field.creatorNotes',
    creator: 'library.editor.field.creator',
    character_version: 'library.editor.field.characterVersion',
    tags: 'library.editor.field.tags',
    character_book: 'library.editor.field.characterBook',
    extensions: 'library.editor.field.extensions',
  } as const satisfies Record<string, Key>;

  function reasonLabel(r: string): string {
    const key = reasonKey(r);
    return key ? t(key) : r;
  }

  function label(k: string): string {
    return Object.hasOwn(LABELS, k) ? t(LABELS[k as keyof typeof LABELS]) : k;
  }

  onMount(() => {
    void library.ensure().catch(() => undefined);
    void load();
    // Closing this tab with unsaved changes asks first; switching tabs keeps them.
    return app.guards.add(`character:${id}`, {
      dirty: () => dirty || noteDirty || !!extError,
      save: async () => {
        const noted = await saveAll();
        return noted && !dirty && !conflicts.length;
      },
      discard,
      what: () => text(draft, 'name') || t('library.editor.thisCharacter'),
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

  /** Saves the card and the note; false when the note is not saved. */
  async function saveAll(): Promise<boolean> {
    const wasNoted = noteDirty;
    const cardToo = dirty;
    const noted = (await note?.save()) ?? true;
    if (cardToo) await save();
    else if (wasNoted && noted) app.toast(t('library.editor.saved'));
    return noted;
  }

  async function save(again = true) {
    if (!view || !dirty || saving) return;
    if (extError) {
      app.toast(t('library.editor.fixExtensions'), 'error');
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
      app.toast(t('library.editor.saved'), 'info', { label: t('common.action.undo'), run: () => void undoSave(before, sent) });
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') {
        const found = await catchUp().catch(() => null);
        saving = false;
        if (found === null) app.toast(t('library.editor.changedElsewhere'), 'error');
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
      app.toast(t('library.editor.undone'));
    } catch (e) {
      app.toast(
        e instanceof ApiError && e.code === 'conflict'
          ? t('library.editor.undoConflict')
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
    note?.discard();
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
      if (!v || typeof v !== 'object' || Array.isArray(v)) throw new Error('not an object'); // i18n-ignore: caught below, never shown
      draft.extensions = v;
      extError = '';
    } catch {
      extError = t('library.editor.extensionsInvalid');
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
    app.toast(t('library.editor.greetingRemoved', { n: i + 2 }), 'info', {
      label: t('common.action.undo'),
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
    if (dirty && !await askConfirm(t('library.editor.restoreConfirm'))) return;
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

  // Site names stay as written; only a plain link has a translatable label.
  const SITES: Record<string, string> = { botbooru: 'Botbooru', chub: 'Chub', risu: 'RisuRealm' };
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

  /** A review's suggestion was saved; unsaved edits stay on top. */
  async function accepted(field: string, before: Fields) {
    await catchUp_();
    void library.refresh(id);
    app.toast(t('library.editor.saved'), 'info', { label: t('common.action.undo'), run: () => void undoSave(before, { [field]: true }) });
  }

  function isEmpty(k: string): boolean {
    return !text(draft, k).trim();
  }

  async function trash() {
    const name = text(base, 'name') || t('library.editor.trashThis');
    if (!await askConfirm(t('library.editor.trashConfirm', { name }))) return;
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
      void saveAll();
    }
  }
</script>

{#snippet area(k: string, rows: number, hint = '')}
  <label class="field">
    <span>{label(k)}{#if k in changes}<em class="changed"> {t('library.editor.changed')}</em>{/if}</span>
    {#if hint}<small class="muted">{hint}</small>{/if}
    <ExpandBox label={label(k)}><textarea {rows} value={text(draft, k)} oninput={(e) => setText(k, e.currentTarget.value)}></textarea></ExpandBox>
  </label>
{/snippet}

{#snippet line(k: string)}
  <label class="field">
    <span>{label(k)}{#if k in changes}<em class="changed"> {t('library.editor.changed')}</em>{/if}</span>
    <input value={text(draft, k)} oninput={(e) => setText(k, e.currentTarget.value)} />
  </label>
{/snippet}

<svelte:window onkeydown={onkey} />

{#if error}
  <p class="error pad">{error} <button onclick={load}>{t('common.action.retry')}</button></p>
{:else if !view}
  <p class="muted pad">{t('common.state.loading')}</p>
{:else}
  <div class="editor">
    <div class="bar">
      <strong class="title">{text(draft, 'name') || t('library.editor.unnamed')}</strong>
      {#if dirty || noteDirty}<span class="muted small">{t('library.editor.unsaved', { count: Object.keys(changes).length + Number(noteDirty) })}</span>{/if}
      <span class="grow"></span>
      {#if dirty || noteDirty}<button onclick={discard} disabled={saving}>{t('library.editor.discard')}</button>{/if}
      <button class="primary" onclick={() => void saveAll()} disabled={!(dirty || noteDirty) || saving || !!extError} title={t('library.editor.saveShortcut')}>{saving ? t('common.state.saving') : t('common.action.save')}</button>
    </div>

    {#if conflicts.length}
      <div class="notice" role="alert">
        <p>
          {t('library.editor.conflict', { count: conflicts.length, fields: conflicts.map(label).join(', ') })}
        </p>
        <button onclick={takeTheirs}>{t('library.editor.takeTheirs')}</button>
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
        <button onclick={() => fileInput?.click()}>{t('library.editor.changeImage')}</button>
      </div>
      <div class="meta">
        {@render line('name')}
        <div class="two">
          {@render line('creator')}
          {@render line('character_version')}
        </div>
        {#if entry?.creator}
          {const creator = $derived(entry.creator)}
          <button class="by" onclick={() => app.open({ kind: 'creator', name: creator })}>{t('collections.creator.open', { creator })}</button>
        {/if}
        <div class="field">
          <span>{t('library.editor.libraryTags')}</span>
          <TagPicker characterId={id} />
        </div>
        <div class="field">
          <span>{t('collections.title')}</span>
          <CollectionPicker characterId={id} />
        </div>
        {#if view?.source}
          <p class="source">
            {t('library.editor.from')} <a href={view.source.url} target="_blank" rel="noopener noreferrer">{view.source.kind === 'url' ? t('library.editor.sourceLink') : (SITES[view.source.kind] ?? view.source.kind)}</a>
            {#if view.source.broken_since}<span class="broken" title={view.source.last_error ?? ''}>{t('library.editor.brokenSince', { when: when(view.source.broken_since) })}</span>{/if}
          </p>
        {/if}
        <label class="field">
          <span>{t('library.editor.follow.label')}</span>
          <Select
            value={view?.follow_policy ?? ''}
            label={t('library.editor.follow.aria')}
            options={[
              { value: '', label: t('library.editor.follow.default', { policy: followDefault ? t('library.editor.follow.defaultLatest') : t('library.editor.follow.defaultPin') }) },
              { value: 'pin', label: t('library.editor.follow.pin') },
              { value: 'latest', label: t('library.editor.follow.latest') }
            ]}
            onchange={setFollow}
          />
        </label>
        <DialogueColor {id} />
        <div class="actions">
          <button onclick={startChat} disabled={!entry}>{t('library.editor.startChat')}</button>
          <button aria-pressed={entry?.favorite} onclick={() => entry && library.setFavorite(entry, !entry.favorite).catch((e) => app.toast(errText(e), 'error'))}>
            {entry?.favorite ? t('library.favorite') : t('library.notFavorite')}
          </button>
          <a class="button" href={`/api/characters/${id}/export?format=png`} download>{t('library.editor.exportPng')}</a>
          <a class="button" href={`/api/characters/${id}/export?format=json`} download>{t('library.editor.exportJson')}</a>
          <button class="danger" onclick={trash}>{t('library.editor.trash')}</button>
        </div>
      </div>
    </div>

    {#if view.source || library.updates.has(id)}<UpdatesPanel {id} {view} onchanged={catchUp_} />{/if}

    <CharacterNote bind:this={note} bind:dirty={noteDirty} {id} />
    <ReviewPanel {id} {view} {changes} saving={saving || !!extError} {label} empty={isEmpty} onsave={() => save()} onaccepted={accepted} onstale={catchUp_} />

    {@render area('description', 8)}
    {@render area('personality', 3)}
    {@render area('scenario', 3)}
    {@render area('first_mes', 6)}

    <div class="field">
      <span>{t(LABELS.alternate_greetings)}{#if 'alternate_greetings' in changes}<em class="changed"> {t('library.editor.changed')}</em>{/if}</span>
      {#each greetings as g, i (i)}
        <div class="greeting">
          <ExpandBox label={t('library.editor.greeting', { n: i + 2 })}><textarea rows="3" value={g} oninput={(e) => setGreeting(i, e.currentTarget.value)} aria-label={t('library.editor.greeting', { n: i + 2 })}></textarea></ExpandBox>
          <button class="icon" onclick={() => removeGreeting(i)} aria-label={t('library.editor.removeGreeting', { n: i + 2 })}>✕</button>
        </div>
      {/each}
      <button class="add" onclick={addGreeting}>{t('library.editor.addGreeting')}</button>
    </div>

    {@render area('mes_example', 6, t('library.editor.hint.examples'))}

    <details>
      <summary>{t('library.editor.promptOverrides')}</summary>
      {@render area('system_prompt', 4, t('library.editor.hint.systemPrompt', { macro: '{{original}}' }))}
      {@render area('post_history_instructions', 3, t('library.editor.hint.postHistory'))}
    </details>

    <details bind:open={loreOpen}>
      <summary>{t(LABELS.character_book)}{#if 'character_book' in changes}<em class="changed"> {t('library.editor.changed')}</em>{/if}</summary>
      <LorebookEditor value={draft.character_book} focus={loreEntry} onchange={(b) => (b === undefined ? delete draft.character_book : (draft.character_book = b))} />
    </details>

    <details bind:open={linksOpen}>
      <summary>{t('lorebooks.attached')}</summary>
      {#if linksOpen}<LorebookLinks kind="character" {id} />{/if}
    </details>

    <details>
      <summary>{t('library.editor.notesAndTags')}</summary>
      {@render area('creator_notes', 4, t('library.editor.hint.creatorNotes'))}
      <label class="field">
        <span>{t(LABELS.tags)}{#if 'tags' in changes}<em class="changed"> {t('library.editor.changed')}</em>{/if}</span>
        <small class="muted">{t('library.editor.hint.cardTags')}</small>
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
      <summary>{t('library.editor.extensions')}{#if 'extensions' in changes}<em class="changed"> {t('library.editor.changed')}</em>{/if}</summary>
      <label class="field">
        <small class="muted">{t('library.editor.hint.extensions')}</small>
        <ExpandBox label={t('library.editor.extensionsLabel')}><textarea rows="8" class="mono" value={extText} oninput={(e) => setExtensions(e.currentTarget.value)} aria-label={t('library.editor.extensionsLabel')}></textarea></ExpandBox>
        {#if extError}<small class="error">{extError}</small>{/if}
      </label>
    </details>

    <details>
      <summary>{t('library.editor.versions', { count: view.versions.length })}</summary>
      <ul class="versions">
        {#each view.versions as v (v.id)}
          <li>
            <span>{when(v.created_at)}</span>
            <span class="muted">{reasonLabel(v.reason)}{v.name !== text(base, 'name') ? ` · ${v.name}` : ''}</span>
            <span class="grow"></span>
            {#if v.id === view.version_id}
              <span class="muted small">{t('library.editor.current')}</span>
            {:else}
              <a class="button" href={`/api/characters/${id}/export` + qs({ format: 'png', version: v.id })} download>{t('library.editor.export')}</a>
              <button onclick={() => restore(v.id)}>{t('library.editor.restore')}</button>
            {/if}
          </li>
        {/each}
      </ul>
    </details>
  </div>
{/if}

<style>
  .source { margin: 0; font-size: var(--text-md); }
  .broken { color: var(--danger); margin-left: 6px; font-size: var(--text-sm); }
  .by { justify-self: start; }
  .pad { padding: 16px; }
  .editor { display: grid; gap: 12px; padding: 0 12px 24px; max-width: 900px; margin: 0 auto; }
  .bar { position: sticky; top: 0; z-index: 2; display: flex; gap: 8px; align-items: center; padding: 8px 0; background: var(--bg); border-bottom: 1px solid var(--border); flex-wrap: wrap; }
  .title { font-size: var(--text-xl); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 50%; }
  .grow { flex: 1; }
  .small { font-size: var(--text-sm); }
  .notice { background: var(--bg-2); border: 1px solid var(--accent); border-radius: var(--radius-md); padding: 8px 10px; margin: 0; display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .notice p { margin: 0; flex: 1; }
  .top { display: flex; gap: 14px; flex-wrap: wrap; }
  .avatar { display: grid; gap: 6px; justify-items: center; align-self: flex-start; align-content: start; }
  .avatar img, .ph { width: 160px; aspect-ratio: 2 / 3; object-fit: cover; border-radius: var(--radius); background: var(--bg-2); }
  .ph { display: grid; place-items: center; font-size: var(--text-display); color: var(--muted); }
  .meta { flex: 1; min-width: 240px; display: grid; grid-template-columns: minmax(0, 1fr); gap: 8px; align-content: start; }
  .two { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; }
  .actions { display: flex; gap: 6px; flex-wrap: wrap; }
  .field { display: grid; grid-template-columns: minmax(0, 1fr); gap: 4px; }
  .field input { min-width: 0; }
  .field > span { font-weight: 600; font-size: var(--text-md); }
  .changed { color: var(--accent); font-weight: normal; font-size: var(--text-sm); }
  textarea { width: 100%; resize: vertical; font: inherit; }
  .mono { font-family: var(--mono); font-size: var(--code-box-size); }
  .greeting { display: flex; gap: 6px; align-items: start; }
  .greeting > :global(.xb) { flex: 1; }
  .add { justify-self: start; }
  details { border: 1px solid var(--border); border-radius: var(--radius-md); padding: 6px 10px; }
  details[open] { display: grid; gap: 10px; padding-bottom: 10px; }
  summary { cursor: pointer; font-weight: 600; }
  .versions { list-style: none; margin: 0; padding: 0; display: grid; gap: 4px; }
  .versions li { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; font-size: var(--text-md); }
  a.button { display: inline-block; padding: 4px 10px; border: 1px solid var(--border); border-radius: var(--radius-sm); color: inherit; text-decoration: none; font-size: var(--text-md); }
  .danger { color: var(--danger); }
</style>
