<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- One tracker in the panel of a chat (#855): its switch, what can be done
     with it and, when it is on, its values. They are edited where they
     stand and saved together. -->
<script lang="ts">
  import IconButton from '../ui/IconButton.svelte';
  import Switch from '../ui/Switch.svelte';
  import TrackerValue from './TrackerValue.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import type { ChatTracker, TrackerField } from '../../lib/api/types';
  import type { ChatState } from '../../lib/chat/chat.svelte';
  import { freeName, withoutIds } from '../../lib/chat/trackers.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { attempt, trash } from '../../lib/memory/ops';
  import { askText } from '../../lib/ui/dialog.svelte';

  let { chat, entry, onedit }: { chat: ChatState; entry: ChatTracker; onedit: () => void } = $props();

  const uid = $props.id();
  const trackers = $derived(chat.trackers);
  const x = $derived(entry.tracker);
  const name = $derived(x.name);
  const edit = $derived(trackers.edit(x.id));
  const empty = $derived(Object.keys(entry.state?.values ?? {}).length === 0);

  async function turn(el: HTMLInputElement) {
    await attempt(() => trackers.turn(entry, el.checked));
    // A refusal redraws nothing, so the switch goes back by itself.
    el.checked = trackers.list.find((y) => y.tracker.id === x.id)?.on ?? false;
  }

  function copy() {
    void attempt(async () => {
      const made = await trackers.create(
        freeName(
          t('trackers.copyName', { name }),
          trackers.list.map((y) => y.tracker.name),
        ),
        withoutIds(x.fields),
      );
      app.toast(t('trackers.copied', { name: made.name }), 'info');
    });
  }

  async function save() {
    try {
      await edit.save();
    } catch (e) {
      edit.error = errText(e);
    }
  }

  /** Saves at once: there is nothing left to type. */
  const change = (values: () => Record<string, unknown>) => attempt(() => trackers.change(x.id, values));

  async function addCharacter(f: TrackerField) {
    const there = edit.characters(f.id).map((n) => n.toLowerCase());
    const next = chat.activeMembers.find((m) => !there.includes(m.name.toLowerCase()))?.name;
    const who = await askText(t('trackers.who.prompt'), { value: next });
    if (who && !there.includes(who.toLowerCase())) await change(() => ({ [f.id]: { [who]: {} } }));
  }

  async function removeCharacter(f: TrackerField, who: string) {
    let was: unknown;
    const done = await change(() => {
      was = (trackers.list.find((y) => y.tracker.id === x.id)?.state?.values[f.id] as Record<string, unknown> | undefined)?.[who];
      return { [f.id]: { [who]: null } };
    });
    if (!done) return;
    edit.dropCharacter(f.id, who);
    if (was) app.toast(t('trackers.who.removed', { who }), 'info', { label: t('common.action.undo'), run: () => void change(() => ({ [f.id]: { [who]: was } })) });
  }
</script>

<section class="tracker" aria-labelledby="{uid}-name" data-testid="tracker">
  <header>
    <Switch id="{uid}-on" checked={entry.on} onchange={(el) => void turn(el)} />
    <label for="{uid}-on" aria-label={t('trackers.on', { name })} title={t('trackers.on', { name })}><h3 id="{uid}-name">{name}</h3></label>
    <IconButton icon="edit" label={t('trackers.edit', { name })} onclick={onedit} />
    <IconButton icon="copy" label={t('trackers.copy', { name })} onclick={copy} />
    <IconButton icon="trash" label={t('trackers.delete', { name })} danger onclick={() => void trash('tracker', x, t('trackers.deleted', { name }))} />
  </header>
  {#if entry.on}
    {#if empty}<p class="muted small">{t('trackers.empty')}</p>{/if}
    <form
      onsubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      {#each x.fields as f (f.id)}
        {#if f.kind === 'characters'}
          {#each edit.characters(f.id) as who (who)}
            <fieldset>
              <legend>{who}</legend>
              <span class="remove"><IconButton icon="trash" label={t('trackers.who.remove', { who, field: f.name })} onclick={() => void removeCharacter(f, who)} /></span>
              {#each f.fields ?? [] as inner (inner.id)}
                <TrackerValue {edit} path={[f.id, who, inner.id]} field={inner} {who} onsettled={save} />
              {/each}
            </fieldset>
          {/each}
          <div><button type="button" aria-label={t('trackers.who.addTo', { field: f.name })} disabled={chat.head === null} onclick={() => void addCharacter(f)}>{t('trackers.who.add')}</button></div>
        {:else}
          <TrackerValue {edit} path={[f.id]} field={f} onsettled={save} />
        {/if}
      {/each}
      {#if edit.error}<p class="error" role="alert">{edit.error}</p>{/if}
      {#if edit.changed}
        {#if edit.conflicted}<p class="muted small">{t('trackers.value.settle')}</p>{/if}
        <div class="row">
          <button type="submit" class="primary" disabled={edit.busy || edit.conflicted}>{t('trackers.value.save')}</button>
          <button type="button" disabled={edit.busy} onclick={() => edit.discard()}>{t('trackers.value.discard')}</button>
        </div>
      {/if}
    </form>
  {/if}
</section>

<style>
  .tracker { border: 1px solid var(--border); border-radius: var(--radius-md); padding: 8px 10px; display: grid; grid-template-columns: minmax(0, 1fr); gap: 8px; }
  header { display: flex; align-items: center; gap: 2px; }
  header label { flex: 1; min-width: 0; padding: 6px 8px; cursor: pointer; overflow-wrap: anywhere; }
  h3 { margin: 0; font-size: var(--text-md); }
  form { display: grid; grid-template-columns: minmax(0, 1fr); gap: 8px; }
  fieldset { position: relative; min-width: 0; margin: 6px 0 0; padding: 6px 8px 8px; border: 1px solid var(--border); border-radius: var(--radius-md); display: grid; grid-template-columns: minmax(0, 1fr); gap: 6px; }
  legend { padding: 0 4px; font-weight: 600; font-size: var(--text-md); overflow-wrap: anywhere; }
  .remove { position: absolute; top: -26px; right: 6px; background: var(--panel); }
  p { margin: 0; overflow-wrap: anywhere; }
  .small { font-size: var(--text-sm); }
  .error { color: var(--danger); }
  .row { display: flex; flex-wrap: wrap; gap: 6px; }
</style>
