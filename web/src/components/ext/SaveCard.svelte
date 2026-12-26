<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- A card an extension wrote (EXT-15). The app asks, not the extension:
     the user adds a picture and decides where the card goes. -->
<script lang="ts">
  import { untrack } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, http, newOpId, qs, responseError } from '../../lib/api/http';
  import type { AddCard, CardFile, CharacterCreated, SavedCard, SavedCharacter } from '../../lib/api/types';
  import { type Handover, registry } from '../../lib/ext/registry.svelte';
  import { t } from '../../lib/i18n/index.svelte';
  import { library } from '../../lib/library/library.svelte';
  import { modal } from '../../lib/ui/modal.svelte';

  let { from }: { from: Handover } = $props();
  const card = $derived(from.card);

  /** The picture as a data address, to show it and to send it. */
  let picture = $state('');
  let input: HTMLInputElement | undefined = $state();
  let busy = $state(false);
  let error = $state('');
  /** Sent again unchanged, a request adds one character and not two. */
  let op = newOpId();

  /** The character this card was saved as before. `undefined` until the server said. */
  let saved = $state<SavedCharacter | null>();
  let looking = $state(false);

  /** Asks which character this card belongs to. Saving waits for the answer. */
  async function look() {
    if (from.key === undefined) return void (saved = null);
    looking = true;
    try {
      const { character } = await http.get<SavedCard>(`/api/ext/${from.extension}/cards/saved` + qs({ key: from.key }));
      saved = character;
      op = newOpId();
    } finally {
      looking = false;
    }
  }
  untrack(() => void look().catch((e) => (error = errText(e))));

  const close = () => !busy && registry.settle(null);
  const image = () => (picture ? picture.slice(picture.indexOf(',') + 1) : null);

  function choose(files: FileList | null) {
    const file = files?.[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      picture = String(reader.result);
      op = newOpId();
    };
    reader.onerror = () => (error = errText(reader.error));
    reader.readAsDataURL(file);
  }

  async function run(what: () => Promise<void>) {
    if (busy) return;
    busy = true;
    error = '';
    try {
      await what();
    } catch (e) {
      error = errText(e);
    } finally {
      busy = false;
    }
  }

  const add = () =>
    run(async () => {
      if (saved === undefined) {
        await look();
        // The button said something else when it was pressed.
        if (saved) return;
      }
      const before = saved;
      const body: AddCard = { op_id: op, card, image: image(), ...(from.key === undefined ? {} : { key: from.key }), ...(before ? { base_rev: before.rev } : {}) };
      const { id } = await http.post<CharacterCreated>(`/api/ext/${from.extension}/cards/add`, body).catch(async (e) => {
        // Changed, added or deleted meanwhile: show how it is now, and let the user decide again.
        if (e instanceof ApiError && (e.code === 'conflict' || e.code === 'not_found')) {
          saved = undefined;
          await look().catch(() => undefined);
        }
        throw e;
      });
      app.toast(t(before ? 'extensions.card.updated' : 'extensions.card.added', { name: card.name }), 'info', { label: t('extensions.card.open'), run: () => app.open({ kind: 'character', id }) });
      registry.settle(before ? 'updated' : 'added');
      // It is saved; a list that cannot be read now is read again later.
      void library.refresh(id).catch(() => undefined);
    });

  const download = () =>
    run(async () => {
      const body: CardFile = { card, image: image() };
      const res = await fetch(`/api/ext/${from.extension}/cards/png`, {
        method: 'POST',
        headers: { 'content-type': 'application/json', 'x-rt-csrf': '1' },
        body: JSON.stringify(body),
      });
      if (!res.ok) throw await responseError(res);
      const url = URL.createObjectURL(await res.blob());
      const a = document.createElement('a');
      a.href = url;
      a.download = `${card.name.replace(/[^\p{L}\p{N} _-]/gu, '_').trim() || 'character'}.png`;
      a.click();
      // The browser needs the address until it has started the download.
      setTimeout(() => URL.revokeObjectURL(url), 60_000);
      registry.settle('downloaded');
    });
</script>

<div class="modal" role="dialog" aria-modal="true" aria-labelledby="sc-title" {@attach modal(close)}>
  <form
    class="dialog"
    onsubmit={(e) => {
      e.preventDefault();
      void add();
    }}
  >
    <h2 id="sc-title">{t('extensions.card.title', { name: card.name })}</h2>
    <p class="muted small">{t('extensions.card.by', { name: from.by })}</p>
    {#if saved}
      <p class="small">{t('extensions.card.updates', { name: saved.name })}{#if saved.changed}{' '}<strong>{t('extensions.card.changed', { name: saved.name })}</strong>{/if}</p>
    {/if}
    <div class="picture">
      {#if picture}<img src={picture} alt={t('extensions.card.preview')} />{/if}
      <div class="row">
        <button type="button" disabled={busy} onclick={() => input?.click()}>{t('extensions.card.choose')}</button>
        {#if picture}<button type="button" disabled={busy} onclick={() => ((picture = ''), (op = newOpId()))}>{t('extensions.card.clear')}</button>{/if}
      </div>
      <p class="muted small">{t(saved ? 'extensions.card.keepPicture' : 'extensions.card.pictureHint')}</p>
      <input
        bind:this={input}
        type="file"
        accept="image/png,image/jpeg,image/gif,image/webp"
        aria-label={t('extensions.card.picture')}
        hidden
        onchange={(e) => {
          choose(e.currentTarget.files);
          e.currentTarget.value = '';
        }}
      />
    </div>
    {#if error}<p class="error small" role="alert">{error}</p>{/if}
    <div class="row end">
      <button type="button" disabled={busy} onclick={close}>{t('common.action.cancel')}</button>
      <button type="button" disabled={busy} onclick={download}>{t('extensions.card.download')}</button>
      <button type="submit" class="primary" disabled={busy || looking}>{t(saved ? 'extensions.card.update' : 'extensions.card.add')}</button>
    </div>
  </form>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 40; padding: 12px; }
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(480px, 100%); max-height: 90%; overflow-y: auto; display: grid; gap: 10px; margin: 0; box-sizing: border-box; }
  h2 { margin: 0; font-size: var(--text-2xl); overflow-wrap: anywhere; }
  p { margin: 0; }
  .picture { display: grid; gap: 8px; }
  img { max-width: 100%; max-height: 40vh; border-radius: var(--radius); justify-self: start; }
  .small { font-size: var(--text-sm); }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  .end { justify-content: flex-end; }
  .primary { background: var(--accent); color: var(--bg); border: none; }
</style>
