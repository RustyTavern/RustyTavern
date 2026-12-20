<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Tag vocabulary (TAG-02): how tags from imported cards are treated, and
     the queue of new tags waiting for a look. Approve keeps a tag; merge
     and delete work here as on the list above. -->
<script lang="ts">
  import { onDestroy } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import type { TagInfo } from '../../lib/api/types';
  import { library } from '../../lib/library/library.svelte';

  interface Pending {
    tag: TagInfo;
    characters: number;
  }

  const MODES = [
    { value: 'open', label: 'Open', text: 'New tags from imported cards are added as they are.' },
    { value: 'suggest', label: 'Review', text: 'New tags are added and shown, and listed here so you can keep, merge or delete them.' },
    { value: 'strict', label: 'Strict', text: 'New tags stay hidden from your cards until you approve them here.' },
  ];

  let mode = $state<string>('suggest');
  let pending = $state<Pending[] | null>(null);
  let picked = $state<Set<number>>(new Set());
  let into = $state<number | null>(null);
  let busy = $state(false);
  let error = $state('');

  async function load() {
    try {
      const r = await http.get<{ mode: string; tags: Pending[] }>('/api/tags/review');
      mode = r.mode;
      pending = r.tags;
      picked = new Set([...picked].filter((id) => r.tags.some((p) => p.tag.id === id)));
      error = '';
    } catch (e) {
      error = errText(e);
    }
  }

  $effect(() => {
    void library.rulesRev;
    void app.userSettings['tags.vocabulary']?.value;
    void load();
  });

  // An imported card can add tags to the queue; its event names only the card.
  let timer: ReturnType<typeof setTimeout> | undefined;
  const stop = app.onAnyEvent((e) => {
    if (e.kind !== 'character') return;
    clearTimeout(timer);
    timer = setTimeout(() => void load(), 300);
  });
  onDestroy(() => {
    stop();
    clearTimeout(timer);
  });

  async function setMode(v: string) {
    try {
      await app.setUserSetting('tags.vocabulary', v);
      mode = v;
      // Tags already hidden stay hidden until kept; reload so the list matches the server.
      await library.load();
      await load();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  function toggle(id: number, on: boolean) {
    const next = new Set(picked);
    if (on) next.add(id);
    else next.delete(id);
    picked = next;
  }

  const sel = $derived((pending ?? []).filter((p) => picked.has(p.tag.id)));
  const ids = () => sel.map((p) => p.tag.id);
  // Merge targets: any live tag, approved ones first; the target is approved by the merge.
  const targets = $derived([...library.tags].filter((t) => !picked.has(t.id)).sort((a, b) => Number(a.review !== null) - Number(b.review !== null) || a.name.localeCompare(b.name)));

  async function act(f: () => Promise<unknown>, done: string) {
    busy = true;
    try {
      await f();
      picked = new Set();
      into = null;
      await library.load();
      await load();
      app.toast(done);
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  const approve = (list: number[]) =>
    act(() => http.post('/api/tags/review/approve', { op_id: newOpId(), ids: list }), list.length === 1 ? 'Tag kept.' : `${list.length} tags kept.`);

  function merge() {
    const target = into;
    if (target === null || !sel.length) return;
    const name = library.tags.find((t) => t.id === target)?.name ?? '';
    if (!confirm(`Merge ${sel.length === 1 ? `"${sel[0]!.tag.name}"` : `${sel.length} tags`} into "${name}"? Later imports file ${sel.length === 1 ? 'this name' : 'these names'} under "${name}".`)) return;
    void act(() => http.post('/api/tags/merge', { op_id: newOpId(), from: ids(), into: target }), `Merged into "${name}".`);
  }

  function remove() {
    if (!sel.length) return;
    if (!confirm(`Delete ${sel.length === 1 ? `"${sel[0]!.tag.name}"` : `${sel.length} tags`}? Later imports leave ${sel.length === 1 ? 'this name' : 'these names'} off. You can restore from the trash.`)) return;
    void act(() => http.post('/api/tags/delete', { op_id: newOpId(), ids: ids() }), 'Deleted.');
  }
</script>

<section class="review">
  <h3>New tags from imports</h3>
  <div class="modes" role="radiogroup" aria-label="How to treat new tags">
    {#each MODES as m (m.value)}
      <label class="mode">
        <input type="radio" name="tags-vocabulary" value={m.value} checked={mode === m.value} onchange={() => setMode(m.value)} />
        <span><b>{m.label}</b> <span class="muted small">{m.text}</span></span>
      </label>
    {/each}
  </div>
  <p class="muted small">Merge and delete rules and spelling variants apply in every mode.</p>

  {#if error}
    <p class="error small">{error} <button class="icon" onclick={load}>Retry</button></p>
  {:else if pending && pending.length}
    <div class="row">
      <span class="small">{pending.length} waiting{sel.length ? `, ${sel.length} selected` : ''}</span>
      <span class="grow"></span>
      <button disabled={busy} onclick={() => approve(sel.length ? ids() : pending!.map((p) => p.tag.id))}>{sel.length ? 'Keep selected' : 'Keep all'}</button>
      {#if sel.length}
        <select value={into === null ? '' : String(into)} onchange={(e) => (into = e.currentTarget.value ? Number(e.currentTarget.value) : null)} aria-label="Merge into">
          <option value="">Merge into…</option>
          {#each targets as t (t.id)}<option value={String(t.id)}>{t.name}{t.review ? ' (new)' : ''}</option>{/each}
        </select>
        <button disabled={busy || into === null} onclick={merge}>Merge</button>
        <button disabled={busy} onclick={remove}>Delete</button>
      {/if}
    </div>
    <ul>
      {#each pending as p (p.tag.id)}
        <li>
          <input type="checkbox" checked={picked.has(p.tag.id)} onchange={(e) => toggle(p.tag.id, e.currentTarget.checked)} aria-label="Select {p.tag.name}" />
          <span class="name">{p.tag.name}</span>
          {#if p.tag.review === 'hidden'}<span class="badge small" title="Hidden from your cards until you keep it">hidden</span>{/if}
          <span class="muted small">{p.characters} {p.characters === 1 ? 'card' : 'cards'}</span>
          <span class="grow"></span>
          <button class="link" disabled={busy} onclick={() => approve([p.tag.id])}>Keep</button>
        </li>
      {/each}
    </ul>
  {:else if pending}
    <p class="muted small">No new tags waiting.</p>
  {/if}
</section>

<style>
  .review { display: grid; gap: 6px; margin-bottom: 8px; padding-bottom: 8px; border-bottom: 1px solid var(--border); }
  h3 { margin: 0; font-size: 14px; }
  .modes { display: grid; gap: 4px; }
  .mode { display: flex; gap: 6px; align-items: baseline; }
  .small { font-size: 12px; margin: 0; }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 2px; max-height: 320px; overflow: auto; }
  li { display: flex; gap: 8px; align-items: center; }
  .name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .grow { flex: 1; }
  .badge { border: 1px solid var(--border); border-radius: 999px; padding: 0 6px; }
  .link { background: none; border: none; color: var(--accent); font-size: 12px; cursor: pointer; padding: 0 4px; }
</style>
