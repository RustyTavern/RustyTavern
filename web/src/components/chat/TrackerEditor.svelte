<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Makes a tracker or changes what one holds (#855). A tracker belongs to
     the user, so a change counts in every chat. -->
<script lang="ts">
  import { tick } from 'svelte';
  import IconButton from '../ui/IconButton.svelte';
  import Select from '../ui/Select.svelte';
  import { errText } from '../../lib/app.svelte';
  import type { Tracker, TrackerField, TrackerFieldKind } from '../../lib/api/types';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { changedElsewhere, MAX_NAME } from '../../lib/chat/trackers.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { askConfirm } from '../../lib/ui/dialog.svelte';
  import { modal } from '../../lib/ui/modal.svelte';

  let { chat, tracker, onclose }: { chat: ChatState; tracker: Tracker | null; onclose: () => void } = $props();

  interface Row {
    key: number;
    id: number;
    name: string;
    kind: TrackerFieldKind;
    min: string;
    max: string;
    fields: Row[];
  }

  const uid = $props.id();
  let keys = 0;
  const bound = (n: number | undefined) => (n === undefined ? '' : String(n));
  const row = (f?: TrackerField): Row => ({ key: ++keys, id: f?.id ?? 0, name: f?.name ?? '', kind: f?.kind ?? 'text', min: bound(f?.min), max: bound(f?.max), fields: (f?.fields ?? []).map(row) });
  const rowsOf = (x: Tracker | null) => (x ? x.fields.map(row) : [row()]);

  // The tracker as it was when this opened: a change elsewhere is a conflict to settle.
  // svelte-ignore state_referenced_locally
  let base = $state.raw(tracker);
  // svelte-ignore state_referenced_locally
  let name = $state(tracker?.name ?? '');
  // svelte-ignore state_referenced_locally
  let rows = $state<Row[]>(rowsOf(tracker));
  let theirs = $state.raw<Tracker | null>(null);
  let error = $state('');
  let busy = $state(false);

  const said = () => JSON.stringify([name, rows]);
  let opened = said();

  const KINDS: { value: TrackerFieldKind; label: string }[] = [
    { value: 'text', label: t('trackers.editor.kinds.text') },
    { value: 'number', label: t('trackers.editor.kinds.number') },
    { value: 'list', label: t('trackers.editor.kinds.list') },
    { value: 'characters', label: t('trackers.editor.kinds.characters') },
  ];

  /** Numbers a field in all of the form, such as 2 or 2.1. */
  const nth = (i: number, within?: number) => (within === undefined ? String(i + 1) : `${within + 1}.${i + 1}`);

  async function add(list: Row[]) {
    const r = row();
    list.push(r);
    await tick();
    document.getElementById(`${uid}-${r.key}`)?.focus();
  }

  function move(list: Row[], i: number, by: 1 | -1) {
    const [r] = list.splice(i, 1);
    list.splice(i + by, 0, r!);
  }

  function pick(r: Row, kind: string) {
    r.kind = kind as TrackerFieldKind;
    if (r.kind === 'characters' && !r.fields.length) r.fields.push(row());
  }

  function fieldOf(r: Row): TrackerField {
    const f: TrackerField = { id: r.id, name: r.name, kind: r.kind };
    if (r.kind === 'characters') f.fields = r.fields.map(fieldOf);
    if (r.kind !== 'number') return f;
    for (const end of ['min', 'max'] as const) {
      const n = r[end].trim();
      if (!n) continue;
      if (!Number.isFinite(Number(n))) throw new Error(t('trackers.editor.notNumber', { name: r.name }));
      f[end] = Number(n);
    }
    return f;
  }

  async function save() {
    if (busy) return;
    busy = true;
    error = '';
    try {
      const fields = rows.map(fieldOf);
      const on = theirs ?? base;
      if (on) await chat.trackers.redefine(on, name, fields);
      else await chat.trackers.add(name, fields);
      onclose();
    } catch (e) {
      const now = changedElsewhere(e);
      if (now) theirs = now;
      else error = errText(e);
    } finally {
      busy = false;
    }
  }

  function takeTheirs() {
    if (!theirs) return;
    base = theirs;
    name = theirs.name;
    rows = rowsOf(theirs);
    opened = said();
    theirs = null;
  }

  async function leave() {
    if (said() === opened || (await askConfirm(t('trackers.editor.leave'), { confirm: t('trackers.editor.leaveYes') }))) onclose();
  }
</script>

{#snippet list(all: Row[], within?: number)}
  {#each all as r, i (r.key)}
    {const number = $derived(nth(i, within))}
    <div class="field" role="group" aria-label={t('trackers.editor.field', { number })}>
      <div class="line">
        <input id="{uid}-{r.key}" type="text" maxlength={MAX_NAME} aria-label={t('trackers.editor.fieldName', { number })} bind:value={r.name} />
        <Select
          value={r.kind}
          label={t('trackers.editor.kind', { number })}
          options={KINDS.filter((k) => within === undefined || k.value !== 'characters')}
          onchange={(v) => pick(r, v)}
        />
        <span class="moves">
        <IconButton icon="up" label={t('trackers.editor.up', { number })} disabled={i === 0} onclick={() => move(all, i, -1)} />
        <IconButton icon="down" label={t('trackers.editor.down', { number })} disabled={i === all.length - 1} onclick={() => move(all, i, 1)} />
        <IconButton icon="trash" label={t('trackers.editor.remove', { number })} disabled={all.length === 1} onclick={() => void all.splice(i, 1)} />
        </span>
      </div>
      {#if r.kind === 'number'}
        <div class="line">
          <label>{t('trackers.editor.min')} <input class="bound" type="text" inputmode="decimal" aria-label={t('trackers.editor.minOf', { number })} bind:value={r.min} /></label>
          <label>{t('trackers.editor.max')} <input class="bound" type="text" inputmode="decimal" aria-label={t('trackers.editor.maxOf', { number })} bind:value={r.max} /></label>
        </div>
      {:else if r.kind === 'characters'}
        <div class="inner">
          <p class="muted small">{t('trackers.editor.each')}</p>
          {@render list(r.fields, i)}
          <div><button type="button" onclick={() => void add(r.fields)}>{t('trackers.editor.addInner')}</button></div>
        </div>
      {/if}
    </div>
  {/each}
{/snippet}

<div class="modal" {@attach modal(() => void leave())} role="dialog" aria-modal="true" aria-labelledby="{uid}-title">
  <form
    class="dialog"
    onsubmit={(e) => {
      e.preventDefault();
      void save();
    }}
  >
    <h2 id="{uid}-title">{tracker ? t('trackers.editor.edit') : t('trackers.editor.new')}</h2>
    {#if tracker}<p class="muted small">{t('trackers.editor.everywhere')} {t('trackers.editor.kindHint')}</p>{/if}
    <label class="name">{t('trackers.editor.name')} <input type="text" maxlength={MAX_NAME} data-autofocus bind:value={name} /></label>
    <h3>{t('trackers.editor.fields')}</h3>
    {@render list(rows)}
    <div><button type="button" onclick={() => void add(rows)}>{t('trackers.editor.addField')}</button></div>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    {#if theirs}
      <div class="conflict">
        <p role="alert">{t('trackers.editor.conflict')}</p>
        <button type="button" disabled={busy} onclick={() => void save()}>{t('trackers.editor.keepMine')}</button>
        <button type="button" disabled={busy} onclick={takeTheirs}>{t('trackers.editor.takeTheirs')}</button>
      </div>
    {/if}
    <div class="line end">
      <button type="button" onclick={() => void leave()}>{t('common.action.cancel')}</button>
      <button type="submit" class="primary" disabled={busy || !!theirs}>{tracker ? t('common.action.save') : t('trackers.editor.create')}</button>
    </div>
  </form>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 31; padding: 12px 12px calc(12px + var(--kb)); }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(600px, 100%); max-height: 92%; overflow: hidden auto; display: grid; grid-template-columns: minmax(0, 1fr); gap: 10px; box-sizing: border-box; align-content: start; }
  h2 { margin: 0; font-size: var(--text-xl); }
  h3 { margin: 0; font-size: var(--text-md); }
  p { margin: 0; overflow-wrap: anywhere; }
  .small { font-size: var(--text-sm); }
  .error { color: var(--danger); }
  .name { display: grid; gap: 4px; }
  .field { display: grid; grid-template-columns: minmax(0, 1fr); gap: 6px; }
  .line { display: flex; flex-wrap: wrap; gap: 4px; align-items: center; }
  .line > input { flex: 1 1 130px; min-width: 0; }
  .moves { display: flex; margin-left: auto; }
  .end { justify-content: flex-end; gap: 8px; }
  .bound { width: 6em; }
  .inner { display: grid; grid-template-columns: minmax(0, 1fr); gap: 6px; margin-left: 10px; padding-left: 10px; border-left: 2px solid var(--border); }
  .conflict { display: flex; flex-wrap: wrap; gap: 6px; border: 1px solid var(--accent); border-radius: var(--radius-md); padding: 8px; }
  .conflict p { flex: 1 1 100%; }
</style>
