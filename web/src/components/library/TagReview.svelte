<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Tag vocabulary (TAG-02): how tags from imported cards are treated, and
     the queue of new tags waiting for a look. Approve keeps a tag; merge
     and delete work here as on the list above. -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import { askConfirm } from '../../lib/ui/dialog.svelte';
  import { onDestroy } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import type { TagInfo } from '../../lib/api/types';
  import { library } from '../../lib/library/library.svelte';
  import { t } from '../../lib/i18n/index.svelte';

  interface Pending {
    tag: TagInfo;
    characters: number;
  }

  const MODES = [
    { value: 'open', label: 'tags.review.mode.open.label', text: 'tags.review.mode.open.text' },
    { value: 'suggest', label: 'tags.review.mode.suggest.label', text: 'tags.review.mode.suggest.text' },
    { value: 'strict', label: 'tags.review.mode.strict.label', text: 'tags.review.mode.strict.text' },
  ] as const;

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
  const targets = $derived([...library.tags].filter((x) => !picked.has(x.id)).sort((a, b) => Number(a.review !== null) - Number(b.review !== null) || a.name.localeCompare(b.name)));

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
    act(() => http.post('/api/tags/review/approve', { op_id: newOpId(), ids: list }), t('tags.review.kept', { count: list.length }));

  async function merge() {
    const target = into;
    if (target === null || !sel.length) return;
    const name = library.tags.find((x) => x.id === target)?.name ?? '';
    if (!await askConfirm(t('tags.review.mergeConfirm', { count: sel.length, name: sel[0]!.tag.name, into: name }))) return;
    void act(() => http.post('/api/tags/merge', { op_id: newOpId(), from: ids(), into: target }), t('tags.review.merged', { name }));
  }

  async function remove() {
    if (!sel.length) return;
    if (!await askConfirm(t('tags.review.deleteConfirm', { count: sel.length, name: sel[0]!.tag.name }))) return;
    void act(() => http.post('/api/tags/delete', { op_id: newOpId(), ids: ids() }), t('tags.review.deleted'));
  }
</script>

<section class="review">
  <h3>{t('tags.review.title')}</h3>
  <div class="modes" role="radiogroup" aria-label={t('tags.review.modes')}>
    {#each MODES as m (m.value)}
      <label class="mode">
        <input type="radio" name="tags-vocabulary" value={m.value} checked={mode === m.value} onchange={() => setMode(m.value)} />
        <span><b>{t(m.label)}</b> <span class="muted small">{t(m.text)}</span></span>
      </label>
    {/each}
  </div>
  <p class="muted small">{t('tags.review.rulesApply')}</p>

  {#if error}
    <p class="error small">{error} <button class="icon" onclick={load}>{t('tags.retry')}</button></p>
  {:else if pending && pending.length}
    <div class="row">
      <span class="small">{sel.length ? t('tags.review.waitingSelected', { count: pending.length, selected: sel.length }) : t('tags.review.waiting', { count: pending.length })}</span>
      <span class="grow"></span>
      <button disabled={busy} onclick={() => approve(sel.length ? ids() : pending!.map((p) => p.tag.id))}>{sel.length ? t('tags.review.keepSelected') : t('tags.review.keepAll')}</button>
      {#if sel.length}
        <Select
          value={into === null ? '' : String(into)}
          label={t('tags.review.mergeInto')}
          options={[{ value: '', label: t('tags.review.mergeIntoPick') }, ...targets.map((x) => ({ value: String(x.id), label: x.review ? t('tags.review.isNew', { name: x.name }) : x.name }))]}
          onchange={(v) => (into = v ? Number(v) : null)}
        />
        <button disabled={busy || into === null} onclick={merge}>{t('tags.review.merge')}</button>
        <button disabled={busy} onclick={remove}>{t('common.action.delete')}</button>
      {/if}
    </div>
    <ul>
      {#each pending as p (p.tag.id)}
        <li>
          <input type="checkbox" checked={picked.has(p.tag.id)} onchange={(e) => toggle(p.tag.id, e.currentTarget.checked)} aria-label={t('tags.review.select', { name: p.tag.name })} />
          <span class="name">{p.tag.name}</span>
          {#if p.tag.review === 'hidden'}<span class="badge small" title={t('tags.review.hiddenHint')}>{t('tags.review.hidden')}</span>{/if}
          <span class="muted small">{t('tags.review.cards', { count: p.characters })}</span>
          <span class="grow"></span>
          <button class="link" disabled={busy} onclick={() => approve([p.tag.id])}>{t('tags.review.keep')}</button>
        </li>
      {/each}
    </ul>
  {:else if pending}
    <p class="muted small">{t('tags.review.none')}</p>
  {/if}
</section>

<style>
  .review { display: grid; gap: 6px; margin-bottom: 8px; padding-bottom: 8px; border-bottom: 1px solid var(--border); }
  h3 { margin: 0; font-size: var(--text-lg); }
  .modes { display: grid; gap: 4px; }
  .mode { display: flex; gap: 6px; align-items: baseline; }
  .small { font-size: var(--text-sm); margin: 0; }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 2px; max-height: 320px; overflow: auto; }
  li { display: flex; gap: 8px; align-items: center; }
  .name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .grow { flex: 1; }
  .badge { border: 1px solid var(--border); border-radius: var(--radius-pill); padding: 0 6px; }
  .link { background: none; border: none; color: var(--accent); font-size: var(--text-sm); cursor: pointer; padding: 0 4px; }
</style>
