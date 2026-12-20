<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- World Info (PRM-04): lorebooks and their entries. Books stay in the
     SillyTavern world file layout, so export is unchanged. Each save sends
     only the entries that changed, with the book's revision. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, CSRF_HEADER, http, newOpId, qs } from '../../lib/api/http';
  import { ScopeSettings } from '../../lib/settings/scope.svelte';

  interface Summary {
    id: number;
    name: string;
    rev: number;
    entries: number;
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
    data: { entries: Record<string, Entry> };
  }

  const PLACES: { value: number; label: string }[] = [
    { value: 0, label: 'Before the card' },
    { value: 1, label: 'After the card' },
    { value: 4, label: 'In the chat, at a depth' },
  ];
  const LOGIC = ['Any secondary key', 'Not all secondary keys', 'No secondary key', 'All secondary keys'];

  const user = new ScopeSettings('user');
  let books = $state<Summary[]>([]);
  let book = $state<Book | null>(null);
  let entry = $state<Entry | null>(null);
  let filter = $state('');
  let dirty = $state(false);

  const active = $derived(user.get<number[]>('lorebooks', []));
  const entries = $derived.by(() => {
    if (!book) return [] as Entry[];
    const all = Object.values(book.data.entries).sort((a, b) => Number(a.uid) - Number(b.uid));
    const f = filter.trim().toLowerCase();
    if (!f) return all;
    return all.filter((e) => (e.comment ?? '').toLowerCase().includes(f) || keys(e.key).some((k) => k.toLowerCase().includes(f)) || (e.content ?? '').toLowerCase().includes(f));
  });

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
    if (dirty && !confirm('Discard the changes to this entry?')) return;
    try {
      book = await http.get<Book>(`/api/lorebooks/${id}`);
      entry = null;
      dirty = false;
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  onMount(() => {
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
      stopSettings();
      stopBooks();
    };
  });

  async function update(body: Record<string, unknown>): Promise<boolean> {
    if (!book) return false;
    try {
      const r = await http.post<{ rev: number }>(`/api/lorebooks/${book.id}/update`, { op_id: newOpId(), base_rev: book.rev, ...body });
      book.rev = r.rev;
      await loadList();
      return true;
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict') {
        app.toast('This lorebook was changed somewhere else. It has been reloaded; make your change again.', 'info');
        const id = book.id;
        dirty = false;
        await open(id);
      } else {
        app.toast(errText(e), 'error');
      }
      return false;
    }
  }

  async function createBook() {
    const name = prompt('Name for the new lorebook')?.trim();
    if (!name) return;
    try {
      const b = await http.post<Book>('/api/lorebooks', { op_id: newOpId(), name });
      await loadList();
      await open(b.id);
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function renameBook() {
    if (!book) return;
    const name = prompt('New name', book.name)?.trim();
    if (!name || name === book.name) return;
    if (await update({ name })) book.name = name;
  }

  async function deleteBook(b: Summary) {
    if (!confirm(`Move "${b.name}" to the trash?`)) return;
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
      const body = await res.json().catch(() => null);
      if (!res.ok) throw new Error(body?.message ?? `The import failed (${res.status}).`);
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
    dirty = true;
  }

  function edit(e: Entry) {
    if (dirty && !confirm('Discard the changes to this entry?')) return;
    entry = structuredClone($state.snapshot(e)) as Entry;
    dirty = false;
  }

  async function saveEntry() {
    if (!book || !entry) return;
    const e = $state.snapshot(entry) as Entry;
    if (await update({ upsert: { [String(e.uid)]: e } })) {
      book.data.entries[String(e.uid)] = e;
      dirty = false;
    }
  }

  async function deleteEntry(e: Entry) {
    if (!book || !confirm(`Delete the entry "${e.comment || keys(e.key).join(', ') || e.uid}"?`)) return;
    if (await update({ delete: [String(e.uid)] })) {
      delete book.data.entries[String(e.uid)];
      if (entry?.uid === e.uid) entry = null;
    }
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
  <h1>World Info</h1>
  <p class="muted">Lorebooks add facts to the prompt when their keywords come up. Books turned on here apply to every chat; characters can also bring their own.</p>

  <section>
    <ul>
      {#each books as b (b.id)}
        <li class={{ on: book?.id === b.id }}>
          <label class="check" title="Use in every chat"><input type="checkbox" checked={active.includes(b.id)} onchange={(e) => toggleActive(b.id, e.currentTarget.checked)} /></label>
          <button class="link" onclick={() => open(b.id)}>{b.name}</button>
          <span class="muted small">{b.entries} {b.entries === 1 ? 'entry' : 'entries'}</span>
          <span class="grow"></span>
          <a href={`/api/lorebooks/${b.id}/export`} download>Export</a>
          <button class="danger" onclick={() => deleteBook(b)}>Delete</button>
        </li>
      {/each}
    </ul>
    {#if books.length === 0}<p class="muted">No lorebooks yet.</p>{/if}
    <div class="row">
      <button onclick={createBook}>New lorebook</button>
      <label class="file">Import JSON… <input type="file" accept=".json,application/json" onchange={(e) => importFile(e.currentTarget.files?.[0])} /></label>
    </div>
  </section>

  {#if book}
    <section class="book">
      <div class="row">
        <h2>{book.name}</h2>
        <button onclick={renameBook}>Rename</button>
        <span class="grow"></span>
        <input placeholder="Search entries" bind:value={filter} />
        <button onclick={newEntry}>Add entry</button>
      </div>
      <div class="split">
        <ul class="entries">
          {#each entries as e (e.uid)}
            <li class={{ on: entry?.uid === e.uid, off: !!e.disable }}>
              <button class="link" onclick={() => edit(e)}>
                <b>{e.comment || keys(e.key).slice(0, 3).join(', ') || `Entry ${e.uid}`}</b>
                {#if e.constant}<span class="tag">always</span>{/if}
                <span class="muted small">{keys(e.key).join(', ')}</span>
              </button>
            </li>
          {/each}
          {#if entries.length === 0}<li class="muted">No entries{filter ? ' match' : ''}.</li>{/if}
        </ul>

        {#if entry}
          <div class="editor">
            <label><span>Title (for you)</span><input value={entry.comment ?? ''} oninput={(e) => setField('comment', e.currentTarget.value)} /></label>
            <label><span>Keywords, separated by commas</span><input value={keys(entry.key).join(', ')} onchange={(e) => setKeys('key', e.currentTarget.value)} /></label>
            <label><span>Text added to the prompt</span><textarea rows="7" value={entry.content ?? ''} oninput={(e) => setField('content', e.currentTarget.value)}></textarea></label>
            <div class="grid">
              <label class="check"><input type="checkbox" checked={!!entry.constant} onchange={(e) => setField('constant', e.currentTarget.checked)} /> Always on</label>
              <label class="check"><input type="checkbox" checked={!entry.disable} onchange={(e) => setField('disable', !e.currentTarget.checked)} /> Enabled</label>
              <label><span>Placement</span>
                <select value={Number(entry.position ?? 0)} onchange={(e) => setField('position', Number(e.currentTarget.value))}>
                  {#each PLACES as p (p.value)}<option value={p.value}>{p.label}</option>{/each}
                </select>
              </label>
              {#if Number(entry.position) === 4}
                <label><span>Depth (messages from the end)</span><input type="number" min="0" max="1000" value={Number(entry.depth ?? 4)} onchange={(e) => setField('depth', Number(e.currentTarget.value))} /></label>
              {/if}
              <label><span>Order (higher wins the budget)</span><input type="number" value={Number(entry.order ?? 100)} onchange={(e) => setField('order', Number(e.currentTarget.value))} /></label>
              <label><span>Chance (%)</span><input type="number" min="0" max="100" value={Number(entry.probability ?? 100)} onchange={(e) => { setField('probability', Number(e.currentTarget.value)); setField('useProbability', true); }} /></label>
            </div>
            <details>
              <summary>Secondary keywords and matching</summary>
              <div class="grid">
                <label><span>Secondary keywords</span><input value={keys(entry.keysecondary).join(', ')} onchange={(e) => setKeys('keysecondary', e.currentTarget.value)} /></label>
                <label><span>Needs</span>
                  <select value={Number(entry.selectiveLogic ?? 0)} onchange={(e) => { setField('selectiveLogic', Number(e.currentTarget.value)); setField('selective', true); }}>
                    {#each LOGIC as l, i (i)}<option value={i}>{l}</option>{/each}
                  </select>
                </label>
                <label class="check"><input type="checkbox" checked={!!entry.caseSensitive} onchange={(e) => setField('caseSensitive', e.currentTarget.checked)} /> Match case</label>
                <label class="check"><input type="checkbox" checked={entry.matchWholeWords !== false} onchange={(e) => setField('matchWholeWords', e.currentTarget.checked)} /> Whole words only</label>
                <label class="check"><input type="checkbox" checked={!!entry.excludeRecursion} onchange={(e) => setField('excludeRecursion', e.currentTarget.checked)} /> Not triggered by other entries</label>
                <label class="check"><input type="checkbox" checked={!!entry.preventRecursion} onchange={(e) => setField('preventRecursion', e.currentTarget.checked)} /> Does not trigger other entries</label>
              </div>
            </details>
            <div class="row">
              <button onclick={saveEntry} disabled={!dirty}>Save entry</button>
              <button onclick={() => { entry = null; dirty = false; }}>Close</button>
              <span class="grow"></span>
              {#if book.data.entries[String(entry.uid)]}<button class="danger" onclick={() => entry && deleteEntry(entry)}>Delete entry</button>{/if}
            </div>
          </div>
        {/if}
      </div>
    </section>
  {/if}
</div>

<style>
  .wi { padding: 16px; max-width: 1100px; display: grid; gap: 16px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: 22px; }
  h2 { margin: 0; font-size: 16px; }
  p { margin: 0; }
  section { display: grid; gap: 8px; }
  ul { list-style: none; padding: 0; margin: 0; display: grid; gap: 4px; align-content: start; }
  li { display: flex; gap: 10px; align-items: center; background: var(--panel); border-radius: 8px; padding: 6px 10px; flex-wrap: wrap; }
  li.on { outline: 1px solid var(--accent); }
  li.off { opacity: 0.55; }
  .grow { flex: 1; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  .link { background: none; border: none; color: var(--text); padding: 0; cursor: pointer; font: inherit; text-align: left; display: flex; gap: 6px; flex-wrap: wrap; align-items: baseline; }
  .small { font-size: 12px; }
  .tag { font-size: 11px; padding: 1px 6px; border-radius: 6px; background: var(--accent-2); color: var(--text); }
  .split { display: grid; grid-template-columns: minmax(220px, 1fr) 2fr; gap: 12px; align-items: start; }
  @media (max-width: 760px) { .split { grid-template-columns: 1fr; } }
  .entries { max-height: 70vh; overflow-y: auto; }
  .editor { display: grid; gap: 8px; background: var(--panel); border-radius: 8px; padding: 10px; }
  .editor label { display: grid; gap: 3px; }
  .editor span { font-size: 13px; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(190px, 1fr)); gap: 8px; align-items: end; }
  .check { display: flex !important; gap: 8px; align-items: center; }
  textarea { width: 100%; font-family: inherit; }
  .file { position: relative; overflow: hidden; display: inline-block; padding: 6px 10px; border: 1px solid var(--border); border-radius: 6px; cursor: pointer; }
  .file input { position: absolute; inset: 0; opacity: 0; cursor: pointer; }
  details summary { cursor: pointer; font-size: 13px; margin: 4px 0; }
  .danger { color: var(--danger); }
</style>
