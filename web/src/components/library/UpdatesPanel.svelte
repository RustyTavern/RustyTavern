<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A card's source changed (LIB-07), or a changed copy was dropped in the
     drop folder (LIB-05): check one card on request, see what changed next
     to your own edits, and take it field by field. Nothing changes until
     Accept; the old version stays in the history. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import type { AcceptUpdate, CharacterView, DismissUpdate, RemoteUpdate, RemoteUpdateView, SetWatch } from '../../lib/api/types';
  import { library } from '../../lib/library/library.svelte';
  import { fmt, t } from '../../lib/i18n/index.svelte';

  let { id, view, onchanged }: { id: number; view: CharacterView; onchanged: () => Promise<void> } = $props();

  let update = $state<RemoteUpdate | null>(null);
  let keep = $state<Record<string, boolean>>({});
  let keepImage = $state(false);
  let busy = $state(false);
  let checked = $state('');

  // A character with no source can still have an update waiting, from a
  // card dropped in the drop folder; the library's list knows about it.
  const updateId = $derived(view.source?.update_id ?? (library.updates.has(id) ? 0 : null));
  const newLabel = $derived(view.source ? t('tags.updates.atSource') : t('tags.updates.newCard'));

  async function load() {
    if (updateId === null) {
      update = null;
      return;
    }
    try {
      const r = await http.get<RemoteUpdateView>(`/api/characters/${id}/remote-update`);
      update = r.update;
      // Where both sides changed a field, keeping yours is the safe default.
      keep = Object.fromEntries((r.update?.changes ?? []).map((c) => [c.field, r.update!.conflicts.includes(c.field)]));
      keepImage = false;
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  $effect(() => {
    void updateId;
    void load();
  });

  async function check() {
    busy = true;
    checked = '';
    try {
      const r = await http.post<{ status: 'unchanged' | 'update' | 'gone' }>(`/api/characters/${id}/check`, {});
      checked =
        r.status === 'unchanged'
          ? t('tags.updates.unchanged')
          : r.status === 'gone'
            ? t('tags.updates.gone')
            : t('tags.updates.newer');
      await onchanged();
      void library.loadUpdates();
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  const auto = $derived(view.source?.kind !== 'botbooru');
  const defaultDays = $derived(Number(app.userSettings['library.check_interval_days']?.value ?? 7) || 7);
  const days = $derived(view.source?.check_interval ? Math.round(view.source.check_interval / 86400) : null);

  /** Turns automatic checks on or off, with this card's interval (`null` uses the default). */
  async function setWatch(watch: boolean, interval: number | null) {
    const body: SetWatch = { op_id: newOpId(), watch, check_interval_days: interval };
    try {
      await http.post(`/api/characters/${id}/watch`, body);
      await onchanged();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  async function accept() {
    if (!update) return;
    busy = true;
    const body: AcceptUpdate = {
      op_id: newOpId(),
      base_rev: view.rev,
      update_id: update.id,
      keep: Object.keys(keep).filter((k) => keep[k]),
      keep_image: keepImage,
    };
    try {
      await http.post(`/api/characters/${id}/remote-update/accept`, body);
      app.toast(t('tags.updates.taken'));
      await onchanged();
      void library.loadUpdates();
    } catch (e) {
      app.toast(errText(e), 'error');
      await onchanged();
    } finally {
      busy = false;
    }
  }

  async function dismiss() {
    if (!update) return;
    busy = true;
    const body: DismissUpdate = { op_id: newOpId(), update_id: update.id };
    try {
      await http.post(`/api/characters/${id}/remote-update/dismiss`, body);
      await onchanged();
      void library.loadUpdates();
    } catch (e) {
      app.toast(errText(e), 'error');
    } finally {
      busy = false;
    }
  }

  function show(v: unknown): string {
    if (v === undefined || v === null) return t('tags.updates.empty');
    return typeof v === 'string' ? v || t('tags.updates.empty') : JSON.stringify(v, null, 2);
  }

  const LABEL = {
    first_mes: 'tags.updates.field.firstMes',
    mes_example: 'tags.updates.field.mesExample',
    alternate_greetings: 'tags.updates.field.alternateGreetings',
    character_book: 'tags.updates.field.characterBook',
    system_prompt: 'tags.updates.field.systemPrompt',
    post_history_instructions: 'tags.updates.field.postHistoryInstructions',
    creator_notes: 'tags.updates.field.creatorNotes',
  } as const;
  const label = (f: string) =>
    f in LABEL ? t(LABEL[f as keyof typeof LABEL]) : f.replace(/_/g, ' ').replace(/^./, (c) => c.toUpperCase());
</script>

<section class="updates">
  <div class="row">
    <h3>{t('tags.updates.title')}</h3>
    <span class="grow"></span>
    {#if view.source}<button onclick={check} disabled={busy}>{busy && !update ? t('tags.updates.checking') : t('tags.updates.check')}</button>{/if}
  </div>
  {#if checked}<p class="muted small">{checked}</p>{/if}
  {#if !view.source}
    <p class="muted small">{t('tags.updates.dropped')}</p>
  {:else if auto}
    <div class="row small">
      <label><input type="checkbox" checked={view.source?.watch !== false} onchange={(e) => setWatch(e.currentTarget.checked, days)} /> {t('tags.updates.auto')}</label>
      <label>
        {t('tags.updates.every')}
        <input
          class="days"
          type="number"
          min="1"
          step="1"
          value={days ?? ''}
          placeholder={String(defaultDays)}
          disabled={view.source?.watch === false}
          aria-label={t('tags.updates.daysLabel')}
          onchange={(e) => {
            const v = e.currentTarget.value.trim() === '' ? null : Math.max(1, Math.round(Number(e.currentTarget.value)));
            if (v === null || Number.isFinite(v)) void setWatch(true, v);
          }}
        />
        {days === null ? t('tags.updates.daysDefault') : t('tags.updates.days')}
      </label>
    </div>
  {:else}
    <p class="muted small">{t('tags.updates.botbooru')}</p>
  {/if}

  {#if update}
    <p class="small">
      {update.remote_updated
        ? t('tags.updates.foundChanged', { when: fmt.dateTime(update.found_at * 1000), changed: update.remote_updated })
        : t('tags.updates.found', { when: fmt.dateTime(update.found_at * 1000) })}
      {#if update.yours.length}{t('tags.updates.yours', { fields: update.yours.map((y) => label(y.field)).join(', ') })}{/if}
    </p>
    {#if update.changes.length === 0 && !update.image_changed}
      <p class="muted small">{t('tags.updates.hiddenOnly')}</p>
    {/if}
    <ul>
      {#each update.changes as c (c.field)}
        <li class={{ conflict: update.conflicts.includes(c.field) }}>
          <div class="row">
            <b>{label(c.field)}</b>
            <span class="muted small">{c.change}</span>
            {#if update.conflicts.includes(c.field)}<span class="warn small">{t('tags.updates.youToo')}</span>{/if}
            <span class="grow"></span>
            <label class="small"><input type="checkbox" bind:checked={keep[c.field]} /> {t('tags.updates.keepMine')}</label>
          </div>
          <div class="cmp">
            <div class={{ dim: !keep[c.field] }}><span class="muted small">{t('tags.updates.now')}</span><pre>{show(c.current)}</pre></div>
            <div class={{ dim: keep[c.field] }}><span class="muted small">{newLabel}</span><pre>{show(c.new)}</pre></div>
          </div>
        </li>
      {/each}
      {#if update.image_changed}
        <li>
          <div class="row">
            <b>{t('tags.updates.image')}</b>
            <span class="grow"></span>
            <label class="small"><input type="checkbox" bind:checked={keepImage} /> {t('tags.updates.keepMine')}</label>
          </div>
          <div class="cmp imgs">
            {#if view.image}<img src={`/api/images/${view.image}/small`} alt={t('tags.updates.current')} class={{ dim: !keepImage }} />{/if}
            {#if update.image_hash}<img src={`/api/images/${update.image_hash}/small`} alt={newLabel} class={{ dim: keepImage }} />{/if}
          </div>
        </li>
      {/if}
    </ul>
    <div class="row">
      <button onclick={accept} disabled={busy}>{t('tags.updates.take')}</button>
      <button onclick={dismiss} disabled={busy}>{t('common.action.dismiss')}</button>
    </div>
  {/if}
</section>

<style>
  .updates { display: grid; gap: 8px; border: 1px solid var(--border); border-radius: var(--radius); padding: 10px; }
  h3 { margin: 0; font-size: var(--text-base); }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .grow { flex: 1; }
  .days { width: 60px; }
  .small { font-size: var(--text-sm); margin: 0; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 10px; }
  li.conflict { border-left: 3px solid var(--accent); padding-left: 8px; }
  .warn { color: var(--accent); }
  .cmp { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
  pre { white-space: pre-wrap; word-break: break-word; max-height: 160px; overflow: auto; margin: 2px 0 0; font: inherit; font-size: var(--text-sm); background: var(--bg-2); padding: 6px; border-radius: var(--radius-sm); }
  .dim { opacity: 0.45; }
  .imgs img { width: 96px; height: 96px; object-fit: cover; border-radius: var(--radius-md); }
  @media (max-width: 520px) { .cmp { grid-template-columns: 1fr; } }
</style>
