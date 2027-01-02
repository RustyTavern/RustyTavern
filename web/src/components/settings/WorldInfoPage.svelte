<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- World Info (PRM-04): lorebooks and their entries. Books stay in the
     SillyTavern world file layout, so export is unchanged. Each save sends
     only the entries that changed, with the book's revision. -->
<script lang="ts">
  import { SvelteSet } from 'svelte/reactivity';
  import Select from '../ui/Select.svelte';
  import LoreBulkBar from './LoreBulkBar.svelte';
  import ExpandBox from '../ui/ExpandBox.svelte';
  import { askConfirm, askText } from '../../lib/ui/dialog.svelte';
  import { onMount, untrack } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, CSRF_HEADER, http, newOpId, qs, responseError } from '../../lib/api/http';
  import { loreFocus } from '../../lib/library/loreFocus.svelte';
  import { guardKey, insideSettings } from '../../lib/settings/place';
  import { ScopeSettings } from '../../lib/settings/scope.svelte';
  import { t } from '../../lib/i18n/index.svelte';

  interface Summary {
    id: number;
    name: string;
    rev: number;
    entries: number;
    priority: number;
  }
  type Entry = Record<string, unknown> & {
    uid: number;
    key: string[];
    keysecondary: string[];
    comment: string;
    content: string;
  };
  interface Book {
    id: number;
    name: string;
    rev: number;
    priority: number;
    data: { entries: Record<string, Entry> };
    /** Entries that can be turned into memories (#96). */
    memory_entries?: number;
  }

  const PLACES = [
    { value: 0, label: 'settings.worldInfo.place.beforeCard' },
    { value: 1, label: 'settings.worldInfo.place.afterCard' },
    { value: 4, label: 'settings.worldInfo.place.atDepth' },
  ] as const;
  /** In SillyTavern's selectiveLogic order: the index is the stored value. */
  const LOGIC = [
    'settings.worldInfo.logic.anySecondary',
    'settings.worldInfo.logic.notAllSecondary',
    'settings.worldInfo.logic.noSecondary',
    'settings.worldInfo.logic.allSecondary',
  ] as const;

  const user = new ScopeSettings('user');
  let books = $state<Summary[]>([]);
  let book = $state<Book | null>(null);
  let entry = $state<Entry | null>(null);
  let filter = $state('');
  let bookFilter = $state('');
  let dirty = $state(false);
  /** The entry as it was when editing began; `null` for a new one. */
  let entryBase: Entry | null = null;
  /** Saving found the entry changed elsewhere: the user picks a side. */
  let entryConflict = $state(false);

  const shownBooks = $derived.by(() => {
    const f = bookFilter.trim().toLowerCase();
    return f ? books.filter((b) => b.name.toLowerCase().includes(f)) : books;
  });
  const active = $derived(user.get<number[]>('lorebooks', []));
  const entries = $derived.by(() => {
    if (!book) return [] as Entry[];
    const all = Object.values(book.data.entries).sort((a, b) => Number(a.uid) - Number(b.uid));
    const f = filter.trim().toLowerCase();
    if (!f) return all;
    return all.filter((e) => (e.comment ?? '').toLowerCase().includes(f) || keys(e.key).some((k) => k.toLowerCase().includes(f)) || (e.content ?? '').toLowerCase().includes(f));
  });

  /** Uids of the entries picked for a bulk action. */
  const picked = new SvelteSet<string>();
  let bulkBusy = $state(false);

  // An entry that was deleted elsewhere is no longer picked. Entries the
  // search hides still are, and the bar counts them.
  const pickedUids = $derived(book ? [...picked].filter((uid) => book!.data.entries[uid]) : []);
  const allShown = $derived(entries.length > 0 && entries.every((e) => picked.has(String(e.uid))));

  function keys(v: unknown): string[] {
    return Array.isArray(v) ? v.map(String) : typeof v === 'string' && v ? [v] : [];
  }

  async function loadList() {
    try {
      books = await http.get<Summary[]>('/api/lorebooks');
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function open(id: number) {
    if (dirty && !await askConfirm(t('settings.worldInfo.discardConfirm'))) return;
    try {
      const next = await http.get<Book>(`/api/lorebooks/${id}`);
      if (next.id !== book?.id) picked.clear();
      book = next;
      entry = null;
      dirty = false;
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  /** Opens one entry, asked for from a reply's lore list (PRM-08). */
  async function show(id: number, uid: string) {
    if (book?.id !== id || !book.data.entries[uid]) await open(id);
    if (book?.id !== id) return;
    const e = book.data.entries[uid];
    if (!e) app.toast(t('settings.worldInfo.entryGone'), 'info');
    else if (entry?.uid !== e.uid) edit(e);
  }

  // This page stays alive while hidden, so a request can arrive at any time.
  // It is meant for the page inside Settings, not for one in its own tab.
  const inside = insideSettings();
  $effect(() => {
    const want = loreFocus.book;
    if (!want || !inside) return;
    loreFocus.book = null;
    untrack(() => void show(want.id, want.entry));
  });

  const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

  onMount(() => {
    // Closing this tab with an unsaved entry asks first.
    const stopGuard = app.guards.add(guardKey('world_info'), {
      dirty: () => dirty && !!entry,
      save: saveEntry,
      discard: () => {
        entry = null;
        dirty = false;
      },
      what: () => (entry?.comment ? t('settings.worldInfo.unsavedNamed', { name: entry.comment }) : t('settings.worldInfo.unsaved')),
    });
    loadList();
    user.load();
    const stopSettings = user.follow();
    const stopBooks = app.onAnyEvent((e) => {
      if (e.kind !== 'lorebook') return;
      void loadList();
      const p = e.payload as { id: number };
      // Another tab changed the open book: reload it unless an entry here
      // has unsaved changes (saving then gets a conflict and reloads).
      if (book && p.id === book.id && (e.rev ?? 0) > book.rev && !dirty) void open(book.id);
    });
    return () => {
      stopGuard();
      stopSettings();
      stopBooks();
    };
  });

  async function update(body: Record<string, unknown>, onConflict?: () => Promise<boolean>): Promise<boolean> {
    if (!book) return false;
    try {
      const r = await http.post<{ rev: number }>(`/api/lorebooks/${book.id}/update`, { op_id: newOpId(), base_rev: book.rev, ...body });
      book.rev = r.rev;
      await loadList();
      return true;
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict' && onConflict) return onConflict();
      if (e instanceof ApiError && e.code === 'conflict') {
        app.toast(t('settings.worldInfo.conflict'), 'info');
        // An entry being edited keeps its unsaved text.
        book = await http.get<Book>(`/api/lorebooks/${book.id}`).catch(() => book);
      } else {
        app.toast(errText(e), 'error');
      }
      return false;
    }
  }

  async function createBook() {
    const name = await askText(t('settings.worldInfo.newBookPrompt'));
    if (!name) return;
    try {
      const b = await http.post<Book>('/api/lorebooks', { op_id: newOpId(), name });
      await loadList();
      await open(b.id);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  /** Saves the open book's priority (PRM-09). */
  async function setPriority(raw: string) {
    if (!book) return;
    const n = Math.trunc(Number(raw));
    if (!Number.isFinite(n) || n === book.priority) return;
    if (await update({ priority: n })) book.priority = n;
  }

  async function renameBook() {
    if (!book) return;
    const name = await askText(t('settings.worldInfo.renamePrompt'), { value: book.name });
    if (!name || name === book.name) return;
    if (await update({ name })) book.name = name;
  }

  async function deleteBook(b: Summary) {
    if (!await askConfirm(t('settings.worldInfo.trashConfirm', { name: b.name }))) return;
    try {
      await http.post('/api/trash/delete', { op_id: newOpId(), kind: 'lorebook', id: b.id, base_rev: b.rev });
      if (active.includes(b.id)) await user.set('lorebooks', active.filter((x) => x !== b.id));
      if (book?.id === b.id) book = null;
      await loadList();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function toggleActive(id: number, on: boolean) {
    const next = on ? [...new Set([...active, id])] : active.filter((x) => x !== id);
    await user.set('lorebooks', next.length ? next : null);
  }

  async function importFile(file: File | undefined) {
    if (!file) return;
    try {
      const res = await fetch('/api/lorebooks/import' + qs({ op_id: newOpId(), name: file.name.replace(/\.json$/i, '') }), {
        method: 'POST',
        headers: { [CSRF_HEADER]: '1', 'content-type': 'application/json' },
        body: file,
        credentials: 'same-origin',
      });
      if (!res.ok) throw await responseError(res);
      const body = await res.json();
      await loadList();
      await open(body.id);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  function newEntry() {
    if (!book) return;
    const uids = Object.keys(book.data.entries).map(Number);
    const uid = uids.length ? Math.max(...uids) + 1 : 0;
    entry = { uid, key: [], keysecondary: [], comment: '', content: '', constant: false, selective: true, selectiveLogic: 0, order: 100, position: 0, depth: 4, probability: 100, useProbability: true, disable: false };
    entryBase = null;
    entryConflict = false;
    dirty = true;
  }

  async function closeEntry() {
    if (dirty && !(await askConfirm(t('settings.worldInfo.discardConfirm')))) return;
    entry = null;
    dirty = false;
  }

  async function edit(e: Entry) {
    if (dirty && !await askConfirm(t('settings.worldInfo.discardConfirm'))) return;
    entry = structuredClone($state.snapshot(e)) as Entry;
    entryBase = structuredClone($state.snapshot(e)) as Entry;
    entryConflict = false;
    dirty = false;
  }

  /**
   * The book changed elsewhere while this entry was edited. Reload it and
   * keep the draft; if this entry itself changed there, the user picks.
   */
  async function entryConflictCheck(e: Entry, retry: () => Promise<boolean>): Promise<boolean> {
    if (!book) return false;
    book = await http.get<Book>(`/api/lorebooks/${book.id}`);
    const theirs = book.data.entries[String(e.uid)];
    if (same(theirs ?? null, entryBase)) return retry();
    // Saving again from here keeps the user's text over that change.
    entryBase = theirs ? (structuredClone($state.snapshot(theirs)) as Entry) : null;
    entryConflict = true;
    return false;
  }

  async function saveEntry(): Promise<boolean> {
    if (!book || !entry) return false;
    const e = $state.snapshot(entry) as Entry;
    const before = entryBase;
    const uid = String(e.uid);
    const ok = await update({ upsert: { [uid]: e } }, () => entryConflictCheck(e, saveEntry));
    if (!ok || !book) return false;
    book.data.entries[uid] = e;
    entryBase = structuredClone(e);
    entryConflict = false;
    dirty = false;
    app.toast(t('settings.worldInfo.entrySaved'), 'info', {
      label: t('common.action.undo'),
      run: () => void (before ? putBack(before) : removeQuietly(uid)),
    });
    return true;
  }

  function takeTheirsEntry() {
    if (!book || !entry) return;
    const theirs = book.data.entries[String(entry.uid)];
    entryConflict = false;
    dirty = false;
    if (theirs) edit(theirs);
    else entry = null;
  }

  /** Writes an earlier copy of an entry back (undo). */
  async function putBack(old: Entry) {
    if (!book) return;
    const uid = String(old.uid);
    if (await update({ upsert: { [uid]: old } })) {
      book.data.entries[uid] = old;
      if (entry?.uid === old.uid && !dirty) edit(old);
      app.toast(t('settings.worldInfo.undone'));
    }
  }

  const entryName = (e: Entry) => e.comment || keys(e.key).slice(0, 3).join(', ') || t('settings.worldInfo.entryNumber', { uid: e.uid });

  function pickAllShown(on: boolean) {
    for (const e of entries) {
      if (on) picked.add(String(e.uid));
      else picked.delete(String(e.uid));
    }
  }

  /** Loads the open book again and keeps an entry being edited open. */
  async function reloadBook() {
    await loadList();
    const id = book?.id;
    if (id === undefined) return;
    const now = await http.get<Book>(`/api/lorebooks/${id}`).catch(() => null);
    if (now && book?.id === id) book = now;
  }

  /**
   * Sends a bulk change. A failed one reloads both books, so the next try
   * starts from what is there now.
   */
  async function bulk<T>(path: string, body: Record<string, unknown>): Promise<T | null> {
    bulkBusy = true;
    try {
      return await http.post<T>(path, { op_id: newOpId(), ...body });
    } catch (e) {
      const stale = e instanceof ApiError && e.code === 'conflict';
      const two = 'to' in body;
      app.toast(stale ? t(two ? 'settings.worldInfo.bulk.conflict' : 'settings.worldInfo.conflict') : errText(e), stale ? 'info' : 'error');
      return null;
    } finally {
      await reloadBook();
      bulkBusy = false;
    }
  }

  /** An unsaved draft of an entry that is about to leave the book. */
  async function mayLeave(uids: string[]): Promise<boolean> {
    if (!entry || !dirty || !uids.includes(String(entry.uid))) return true;
    return askConfirm(t('settings.worldInfo.discardConfirm'));
  }

  function closeIfGone(uids: string[]) {
    if (!entry || !uids.includes(String(entry.uid))) return;
    entry = null;
    entryConflict = false;
    dirty = false;
  }

  async function transferPicked(mode: 'move' | 'copy', to: number) {
    const target = books.find((b) => b.id === to);
    const uids = pickedUids;
    if (!book || !target || !uids.length || bulkBusy) return;
    if (mode === 'move' && !(await mayLeave(uids))) return;
    const done = await bulk(`/api/lorebooks/${book.id}/entries/transfer`, { mode, base_rev: book.rev, to, to_base_rev: target.rev, uids });
    if (!done) return;
    if (mode === 'move') closeIfGone(uids);
    picked.clear();
    app.toast(t(mode === 'move' ? 'settings.worldInfo.bulk.moved' : 'settings.worldInfo.bulk.copied', { count: uids.length, name: target.name }), 'info');
  }

  async function deletePicked() {
    const uids = pickedUids;
    if (!book || !uids.length || bulkBusy || !(await mayLeave(uids))) return;
    const done = await bulk<{ trash_ids: number[] }>(`/api/lorebooks/${book.id}/entries/delete`, { base_rev: book.rev, uids });
    if (!done) return;
    closeIfGone(uids);
    picked.clear();
    app.toast(t('settings.worldInfo.bulk.deleted', { count: uids.length }), 'info', {
      label: t('common.action.undo'),
      run: () => void restoreEntries(done.trash_ids),
    });
  }

  /** Turns the entries MemoryBooks wrote into a memory book. */
  async function makeMemories() {
    const count = book?.memory_entries ?? 0;
    if (!book || !count || bulkBusy) return;
    if (!(await askConfirm(t(dirty ? 'settings.worldInfo.memories.confirmUnsaved' : 'settings.worldInfo.memories.confirm', { count })))) return;
    if (!book) return;
    const done = await bulk<{ memories: number; notes: string[] }>(`/api/lorebooks/${book.id}/make-memories`, { base_rev: book.rev });
    if (!done) return;
    entry = null;
    entryConflict = false;
    dirty = false;
    app.toast([t('settings.worldInfo.memories.made', { count: done.memories }), ...done.notes].join(' '), 'info');
  }

  async function restoreEntries(trash_ids: number[]) {
    if (await bulk('/api/lorebooks/entries/restore', { trash_ids })) app.toast(t('settings.worldInfo.restored'));
  }

  async function removeQuietly(uid: string) {
    if (!book) return;
    if (await update({ delete: [uid] })) {
      delete book.data.entries[uid];
      if (String(entry?.uid) === uid && !dirty) entry = null;
      app.toast(t('settings.worldInfo.undone'));
    }
  }

  async function deleteEntry(e: Entry) {
    if (!book || bulkBusy) return;
    const uids = [String(e.uid)];
    const name = entryName(e);
    const done = await bulk<{ trash_ids: number[] }>(`/api/lorebooks/${book.id}/entries/delete`, { base_rev: book.rev, uids });
    if (!done) return;
    closeIfGone(uids);
    app.toast(t('settings.worldInfo.deleted', { name }), 'info', {
      label: t('common.action.undo'),
      run: () => void restoreEntries(done.trash_ids),
    });
  }

  function setKeys(field: 'key' | 'keysecondary', text: string) {
    if (!entry) return;
    entry[field] = text.split(',').map((s) => s.trim()).filter(Boolean);
    dirty = true;
  }

  function setField(field: string, v: unknown) {
    if (!entry) return;
    entry[field] = v;
    dirty = true;
  }
</script>

<div class="wi">
  <h1>{t('settings.index.page.worldInfo')}</h1>
  <p class="muted">{t('settings.worldInfo.intro')}</p>

  <section data-setting={book ? 'lorebooks' : 'lorebooks lore.priority'}>
    {#if books.length}
      <input type="search" class="book-search" aria-label={t('settings.worldInfo.searchBooks')} placeholder={t('settings.worldInfo.searchBooks')} bind:value={bookFilter} />
    {/if}
    <ul>
      {#each shownBooks as b (b.id)}
        <li class={{ on: book?.id === b.id }}>
          <label class="check" title={t('settings.worldInfo.useEverywhere')}><input type="checkbox" checked={active.includes(b.id)} onchange={(e) => toggleActive(b.id, e.currentTarget.checked)} /></label>
          <button class="link" onclick={() => open(b.id)}>{b.name}</button>
          <span class="muted small">{b.priority ? t('settings.worldInfo.entriesPriority', { count: b.entries, priority: b.priority }) : t('settings.worldInfo.entries', { count: b.entries })}</span>
          <span class="grow"></span>
          {#if app.stEnabled}<a href={`/api/lorebooks/${b.id}/export`} download>{t('settings.worldInfo.export')}</a>{/if}
          <button class="danger" onclick={() => deleteBook(b)}>{t('common.action.delete')}</button>
        </li>
      {/each}
    </ul>
    {#if books.length === 0}<p class="muted">{t('settings.worldInfo.noBooks')}</p>{:else if shownBooks.length === 0}<p class="muted">{t('settings.worldInfo.noBookMatch', { query: bookFilter.trim() })}</p>{/if}
    <div class="row">
      <button data-setting="lore.new" onclick={createBook}>{t('settings.worldInfo.newBook')}</button>
      {#if app.stEnabled}<label class="file" data-setting="lore.import">{t('settings.worldInfo.importJson')} <input type="file" accept=".json,application/json" onchange={(e) => importFile(e.currentTarget.files?.[0])} /></label>{/if}
    </div>
  </section>

  {#if book}
    <section class="book">
      <div class="row">
        <h2>{book.name}</h2>
        <button onclick={renameBook}>{t('settings.worldInfo.rename')}</button>
        {#if app.stEnabled && book.memory_entries}
          <button onclick={makeMemories} disabled={bulkBusy}>{t('settings.worldInfo.memories.make')}</button>
        {/if}
        <label class="priority" data-setting="lore.priority" title={t('settings.worldInfo.priorityHelp')}>
          {t('settings.worldInfo.priority')}
          <input type="number" step="1" value={book.priority} onchange={(e) => setPriority(e.currentTarget.value)} />
        </label>
        <span class="grow"></span>
        <input placeholder={t('settings.worldInfo.searchEntries')} bind:value={filter} />
        <button onclick={newEntry}>{t('settings.worldInfo.addEntry')}</button>
      </div>
      {#if entries.length}
        <label class="check all"><input type="checkbox" checked={allShown} onchange={(e) => pickAllShown(e.currentTarget.checked)} /> {t('settings.worldInfo.selectAll')}</label>
      {/if}
      {#if pickedUids.length}
        <LoreBulkBar
          count={pickedUids.length}
          targets={books.filter((b) => b.id !== book?.id)}
          busy={bulkBusy}
          ontransfer={(mode, to) => void transferPicked(mode, to)}
          ondelete={() => void deletePicked()}
          onclear={() => picked.clear()}
        />
      {/if}
      <div class="split">
        <ul class="entries">
          {#each entries as e (e.uid)}
            <li class={{ on: entry?.uid === e.uid, off: !!e.disable }}>
              <input
                type="checkbox"
                aria-label={t('settings.worldInfo.selectEntry', { name: entryName(e) })}
                checked={picked.has(String(e.uid))}
                onchange={(ev) => (ev.currentTarget.checked ? picked.add(String(e.uid)) : picked.delete(String(e.uid)))}
              />
              <button class="link grow" onclick={() => edit(e)}>
                <b>{entryName(e)}</b>
                {#if e.constant}<span class="tag">{t('settings.worldInfo.always')}</span>{/if}
                <span class="muted small">{keys(e.key).join(', ')}</span>
              </button>
            </li>
          {/each}
          {#if entries.length === 0}<li class="muted">{filter ? t('settings.worldInfo.noMatch') : t('settings.worldInfo.noEntries')}</li>{/if}
        </ul>

        {#if entry}
          <div class="editor">
            {#if entryConflict}
              <div class="notice" role="alert">
                <p>{t('settings.worldInfo.entryConflict')}</p>
                <div class="row">
                  <button onclick={() => saveEntry()}>{t('settings.worldInfo.keepMine')}</button>
                  <button onclick={takeTheirsEntry}>{t('settings.worldInfo.takeTheirs')}</button>
                </div>
              </div>
            {/if}
            <label><span>{t('settings.worldInfo.entryTitle')}</span><input value={entry.comment ?? ''} oninput={(e) => setField('comment', e.currentTarget.value)} /></label>
            <label><span>{t('settings.worldInfo.keywords')}</span><input value={keys(entry.key).join(', ')} onchange={(e) => setKeys('key', e.currentTarget.value)} /></label>
            <label><span>{t('settings.worldInfo.content')}</span><ExpandBox label={t('settings.worldInfo.content')}><textarea rows="7" value={entry.content ?? ''} oninput={(e) => setField('content', e.currentTarget.value)}></textarea></ExpandBox></label>
            <div class="grid">
              <label class="check"><input type="checkbox" checked={!!entry.constant} onchange={(e) => setField('constant', e.currentTarget.checked)} /> {t('settings.worldInfo.alwaysOn')}</label>
              <label class="check"><input type="checkbox" checked={!entry.disable} onchange={(e) => setField('disable', !e.currentTarget.checked)} /> {t('settings.worldInfo.enabled')}</label>
              <label><span>{t('settings.worldInfo.placement')}</span>
                <Select value={String(Number(entry.position ?? 0))} options={PLACES.map((p) => ({ value: String(p.value), label: t(p.label) }))} onchange={(v) => setField('position', Number(v))} />
              </label>
              {#if Number(entry.position) === 4}
                <label><span>{t('settings.worldInfo.depth')}</span><input type="number" min="0" max="1000" value={Number(entry.depth ?? 4)} onchange={(e) => setField('depth', Number(e.currentTarget.value))} /></label>
              {/if}
              <label><span>{t('settings.worldInfo.order')}</span><input type="number" value={Number(entry.order ?? 100)} onchange={(e) => setField('order', Number(e.currentTarget.value))} /></label>
              <label><span>{t('settings.worldInfo.chance')}</span><input type="number" min="0" max="100" value={Number(entry.probability ?? 100)} onchange={(e) => { setField('probability', Number(e.currentTarget.value)); setField('useProbability', true); }} /></label>
            </div>
            <details>
              <summary>{t('settings.worldInfo.matching')}</summary>
              <div class="grid">
                <label><span>{t('settings.worldInfo.secondary')}</span><input value={keys(entry.keysecondary).join(', ')} onchange={(e) => setKeys('keysecondary', e.currentTarget.value)} /></label>
                <label><span>{t('settings.worldInfo.needs')}</span>
                  <Select
                    value={String(Number(entry.selectiveLogic ?? 0))}
                    options={LOGIC.map((l, i) => ({ value: String(i), label: t(l) }))}
                    onchange={(v) => { setField('selectiveLogic', Number(v)); setField('selective', true); }}
                  />
                </label>
                <label class="check"><input type="checkbox" checked={!!entry.caseSensitive} onchange={(e) => setField('caseSensitive', e.currentTarget.checked)} /> {t('settings.worldInfo.matchCase')}</label>
                <label class="check"><input type="checkbox" checked={entry.matchWholeWords !== false} onchange={(e) => setField('matchWholeWords', e.currentTarget.checked)} /> {t('settings.worldInfo.wholeWords')}</label>
                <label class="check"><input type="checkbox" checked={!!entry.excludeRecursion} onchange={(e) => setField('excludeRecursion', e.currentTarget.checked)} /> {t('settings.worldInfo.excludeRecursion')}</label>
                <label class="check"><input type="checkbox" checked={!!entry.preventRecursion} onchange={(e) => setField('preventRecursion', e.currentTarget.checked)} /> {t('settings.worldInfo.preventRecursion')}</label>
              </div>
            </details>
            <div class="row">
              <button onclick={() => saveEntry()} disabled={!dirty}>{t('settings.worldInfo.saveEntry')}</button>
              <button onclick={closeEntry}>{t('common.action.close')}</button>
              <span class="grow"></span>
              {#if book.data.entries[String(entry.uid)]}<button class="danger" onclick={() => entry && deleteEntry(entry)}>{t('settings.worldInfo.deleteEntry')}</button>{/if}
            </div>
          </div>
        {/if}
      </div>
    </section>
  {/if}
</div>

<style>
  .notice { border: 1px solid var(--accent); border-radius: var(--radius); padding: 8px 10px; display: grid; gap: 6px; }
  .notice p { margin: 0; }
  .wi { padding: 16px; max-width: 1100px; display: grid; gap: 16px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: var(--text-4xl); }
  h2 { margin: 0; font-size: var(--text-xl); }
  p { margin: 0; }
  section { display: grid; gap: 8px; }
  ul { list-style: none; padding: 0; margin: 0; display: grid; gap: 4px; align-content: start; }
  li { display: flex; gap: 10px; align-items: center; background: var(--panel); border-radius: var(--radius-md); padding: 6px 10px; flex-wrap: wrap; }
  li.on { outline: 1px solid var(--accent); }
  li.off b { color: var(--muted); }
  .grow { flex: 1; }
  .priority { display: flex; gap: 6px; align-items: center; }
  .priority input { width: 6em; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  .link { background: none; border: none; color: var(--text); padding: 0; cursor: pointer; font: inherit; text-align: left; display: flex; gap: 6px; flex-wrap: wrap; align-items: baseline; }
  .small { font-size: var(--text-sm); }
  .tag { font-size: var(--text-xs); padding: 1px 6px; border-radius: var(--radius-sm); background: var(--accent-2); color: var(--on-accent); }
  .split { display: grid; grid-template-columns: minmax(220px, 1fr) 2fr; gap: 12px; align-items: start; }
  @media (max-width: 760px) { .split { grid-template-columns: 1fr; } }
  .entries { max-height: 70vh; overflow-y: auto; }
  .editor { display: grid; gap: 8px; background: var(--panel); border-radius: var(--radius-md); padding: 10px; }
  .editor label { display: grid; gap: 3px; }
  .editor span { font-size: var(--text-md); }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(190px, 1fr)); gap: 8px; align-items: end; }
  .check { display: flex !important; gap: 8px; align-items: center; }
  textarea { width: 100%; font-family: inherit; }
  .file { position: relative; overflow: hidden; display: inline-block; padding: 6px 10px; border: 1px solid var(--border); border-radius: var(--radius-sm); cursor: pointer; }
  .file input { position: absolute; inset: 0; opacity: 0; cursor: pointer; }
  details summary { cursor: pointer; font-size: var(--text-md); margin: 4px 0; }
  .danger { color: var(--danger); }
</style>
