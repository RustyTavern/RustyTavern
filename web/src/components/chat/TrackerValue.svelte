<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- One value of a tracker, always open for typing (#855). When it got
     another value meanwhile, it asks which one counts. -->
<script lang="ts">
  import type { TrackerField } from '../../lib/api/types';
  import type { Path, StateEdit } from '../../lib/chat/trackers.svelte';
  import { fmt, t } from '../../lib/i18n/index.svelte';

  interface Props {
    edit: StateEdit;
    path: Path;
    field: TrackerField;
    /** The character it is about. */
    who?: string;
    /** The last conflict is settled for what is typed. */
    onsettled: () => void;
  }
  let { edit, path, field, who, onsettled }: Props = $props();

  const id = $props.id();
  const text = $derived(edit.text(path));
  const label = $derived(who === undefined ? field.name : t('trackers.value.of', { who, field: field.name }));
  const hint = $derived.by(() => {
    if (field.kind === 'list') return t('trackers.value.perLine');
    const { min, max } = field;
    if (min !== undefined && max !== undefined) return t('trackers.value.range', { min: fmt.number(min), max: fmt.number(max) });
    if (min !== undefined) return t('trackers.value.from', { min: fmt.number(min) });
    return max === undefined ? '' : t('trackers.value.upTo', { max: fmt.number(max) });
  });
  /** Tall enough for its text, without measuring a box that may be hidden. */
  const rows = $derived(Math.min(8, text.split('\n').reduce((n, line) => n + Math.max(1, Math.ceil(line.length / 30)), 0)));

  function key(e: KeyboardEvent) {
    if (e.key !== 'Enter' || !(e.ctrlKey || e.metaKey)) return;
    e.preventDefault();
    if (edit.changed && !edit.conflicted) onsettled();
  }

  function keepMine() {
    edit.keepMine(path);
    if (!edit.conflicted) onsettled();
  }
</script>

<div class="value">
  <label for={id} aria-label={label}>{field.name}{#if hint}<span class="muted hint" id="{id}-hint">{hint}</span>{/if}</label>
  {#if field.kind === 'number'}
    <input {id} type="text" inputmode="decimal" autocomplete="off" value={text} aria-describedby={hint ? `${id}-hint` : undefined} class={{ dirty: edit.dirty(path) }} oninput={(e) => edit.type(path, e.currentTarget.value)} />
  {:else}
    <textarea {id} {rows} value={text} aria-describedby={hint ? `${id}-hint` : undefined} class={{ dirty: edit.dirty(path) }} oninput={(e) => edit.type(path, e.currentTarget.value)} onkeydown={key}></textarea>
  {/if}
  {#if edit.conflict(path)}
    <div class="conflict" data-testid="tracker-conflict">
      <p role="alert">{t('trackers.value.changed')} {edit.stored(path) ? t('trackers.value.now', { value: edit.stored(path) }) : t('trackers.value.nowEmpty')}</p>
      <button type="button" aria-label={t('trackers.value.keepMineOf', { field: label })} onclick={keepMine}>{t('trackers.value.keepMine')}</button>
      <button type="button" aria-label={t('trackers.value.takeTheirsOf', { field: label })} onclick={() => edit.drop(path)}>{t('trackers.value.takeTheirs')}</button>
    </div>
  {/if}
</div>

<style>
  .value { display: grid; grid-template-columns: minmax(70px, 2fr) minmax(0, 5fr); gap: 4px 8px; align-items: start; }
  label { padding-top: 6px; font-size: var(--text-md); overflow-wrap: anywhere; }
  .hint { display: block; font-size: var(--text-sm); }
  input, textarea { width: 100%; box-sizing: border-box; min-width: 0; padding: 5px 8px; }
  textarea { resize: vertical; field-sizing: content; max-height: 40vh; }
  .dirty { border-color: var(--accent); }
  .conflict { grid-column: 1 / -1; display: flex; flex-wrap: wrap; gap: 6px; align-items: center; border: 1px solid var(--accent); border-radius: var(--radius-md); padding: 6px 8px; font-size: var(--text-md); }
  p { margin: 0; flex: 1 1 100%; overflow-wrap: anywhere; white-space: pre-line; }
</style>
