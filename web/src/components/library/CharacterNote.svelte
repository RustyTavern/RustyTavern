<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The user's private note on a character (LIB-16). It has its own
     revision and is saved with the editor's Save button, apart from the
     card. A change from another device never replaces text being typed. -->
<script lang="ts">
  import { untrack } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, http, newOpId } from '../../lib/api/http';
  import type { CharacterNote, SetCharacterNote } from '../../lib/api/types';
  import { t } from '../../lib/i18n/index.svelte';
  import { library } from '../../lib/library/library.svelte';
  import ExpandBox from '../ui/ExpandBox.svelte';

  interface Props {
    id: number;
    dirty?: boolean;
  }
  let { id, dirty = $bindable(false) }: Props = $props();

  let base = $state.raw<CharacterNote | null>(null);
  let draft = $state('');
  /** What another device saved over the text this draft started from. */
  let theirs = $state<string | null>(null);
  let error = $state('');
  let saving = false;
  let loads = -1;
  const url = $derived(`/api/characters/${id}/note`);

  $effect(() => {
    dirty = base !== null && draft !== base.text;
  });

  /** Takes a newer note, keeping text the user changed on top of it. */
  function take(v: CharacterNote) {
    if (base && v.rev <= base.rev) return;
    const typed = base !== null && draft !== base.text && draft !== v.text;
    if (typed) theirs = v.text;
    else {
      draft = v.text;
      theirs = null;
    }
    base = v;
  }

  async function load() {
    try {
      const v = await http.get<CharacterNote>(url);
      error = '';
      // What is being saved may be in this answer; `save` looks again.
      if (!saving) take(v);
    } catch (e) {
      if (!base) error = errText(e);
    }
  }

  // At first, after a reconnect, and when another device saves.
  $effect(() => {
    const all = library.loads;
    const heard = library.noteRevs.get(id) ?? 0;
    untrack(() => {
      if (all !== loads || heard > (base?.rev ?? 0)) void load();
      loads = all;
    });
  });

  /** Saves the note; true when nothing is left to save. */
  export async function save(): Promise<boolean> {
    if (!base || draft === base.text) return true;
    if (saving) return false;
    saving = true;
    const sent = draft;
    const body: SetCharacterNote = { op_id: newOpId(), base_rev: base.rev, text: sent };
    try {
      const saved = await http.post<CharacterNote>(url, body);
      if (saved.rev >= base.rev) base = saved;
      theirs = null;
      return draft === sent;
    } catch (e) {
      saving = false;
      if (e instanceof ApiError && e.code === 'conflict') await load();
      else app.toast(errText(e), 'error');
      return false;
    } finally {
      saving = false;
      if ((library.noteRevs.get(id) ?? 0) > base.rev) void load();
    }
  }

  export function discard() {
    if (base) draft = base.text;
    theirs = null;
  }
</script>

<div class="field">
  <span>{t('collections.note.label')}{#if dirty}<em class="changed"> {t('collections.note.changed')}</em>{/if}</span>
  <small class="muted">{t('collections.note.hint')}</small>
  {#if theirs !== null}
    <div class="notice" role="alert">
      <p>{t('collections.note.conflict')}</p>
      <pre>{theirs || t('collections.note.empty')}</pre>
      <button onclick={discard}>{t('library.editor.takeTheirs')}</button>
    </div>
  {/if}
  {#if error}
    <p class="error">{error} <button onclick={load}>{t('common.action.retry')}</button></p>
  {:else}
    <ExpandBox label={t('collections.note.label')}><textarea rows="3" aria-label={t('collections.note.label')} disabled={!base} bind:value={draft}></textarea></ExpandBox>
  {/if}
</div>

<style>
  .field { display: grid; gap: 4px; }
  .field > span { font-weight: 600; font-size: var(--text-md); }
  .changed { color: var(--accent); font-weight: normal; font-size: var(--text-sm); }
  textarea { width: 100%; resize: vertical; font: inherit; }
  .notice { background: var(--bg-2); border: 1px solid var(--accent); border-radius: var(--radius-md); padding: 8px 10px; display: grid; gap: 8px; justify-items: start; }
  .notice p { margin: 0; }
  pre { margin: 0; max-height: 30vh; width: 100%; overflow: auto; white-space: pre-wrap; overflow-wrap: anywhere; font: inherit; }
</style>
