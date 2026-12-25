<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import CharacterPicker from '../CharacterPicker.svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http } from '../../lib/api/http';
  import type { CopyOffer, CopyPick, CopySize, TabTarget } from '../../lib/api/types';
  import { chatName, searchChats } from '../../lib/chat/chatList';
  import { contents, copyLink, isOrigin } from '../../lib/devices/copyLink';
  import { isLoopbackHost, pairOrigin } from '../../lib/devices/pairing';
  import { t } from '../../lib/i18n/index.svelte';
  import { bytes } from '../../lib/ui/size';

  const SHOW = 100;
  let characters = $state<number[]>([]);
  let withChats = $state(true);
  let chats = $state<number[]>([]);
  let q = $state('');
  let error = $state('');
  let busy = $state(false);
  let size = $state<CopySize | null>(null);
  let offer = $state<CopyOffer | null>(null);
  let origin = $state('');
  let copied = $state(false);

  const pick = $derived<CopyPick>({ characters, chats, character_chats: withChats });
  const any = $derived(characters.length + chats.length > 0);
  const found = $derived(searchChats(app.chats, q));
  const link = $derived(offer && isOrigin(origin) ? copyLink(origin, offer.code) : '');
  const localOnly = $derived(!!offer?.reach.loopback_only && isLoopbackHost(location.hostname));

  const toggle = (list: number[], id: number) => (list.includes(id) ? list.filter((x) => x !== id) : [...list, id]);

  // The size follows the choice, once it rests for a moment. An offer is for
  // the choice it was made with, so it goes when that changes.
  $effect(() => {
    const wanted = pick;
    size = null;
    error = '';
    offer = null;
    if (!any) return;
    const stop = new AbortController();
    const wait = setTimeout(async () => {
      try {
        size = await http.post<CopySize>('/api/copy/size', wanted, { signal: stop.signal });
      } catch (e) {
        if (!stop.signal.aborted) error = errText(e);
      }
    }, 250);
    return () => {
      clearTimeout(wait);
      stop.abort();
    };
  });

  async function make(): Promise<CopyOffer | null> {
    busy = true;
    error = '';
    try {
      return await http.post<CopyOffer>('/api/copy/offers', pick);
    } catch (e) {
      error = errText(e);
      return null;
    } finally {
      busy = false;
    }
  }

  async function saveFile() {
    const made = await make();
    if (!made) return;
    const a = document.createElement('a');
    a.href = `/api/copy/offers/${made.id}/file`;
    a.download = '';
    a.click();
  }

  async function share() {
    const made = await make();
    if (!made) return;
    copied = false;
    if (!isOrigin(origin)) origin = pairOrigin(location, made.reach) ?? location.origin;
    offer = made;
  }

  async function cancel() {
    if (!offer) return;
    try {
      await http.post(`/api/copy/offers/${offer.id}/cancel`, {});
      offer = null;
      app.toast(t('copy.send.cancelled'));
    } catch (e) {
      error = errText(e);
    }
  }

  async function copy() {
    try {
      await navigator.clipboard.writeText(link);
      copied = true;
    } catch {
      app.toast(t('copy.send.copyFailed'), 'error');
    }
  }
</script>

<section class="panel" data-setting="copy.send">
  <h2>{t('copy.send.title')}</h2>
  <h3>{t('copy.send.characters')}</h3>
  <CharacterPicker multiple selected={characters} onpick={(c) => (characters = toggle(characters, c.id))} />
  <label class="opt"><input type="checkbox" bind:checked={withChats} /> {t('copy.send.withChats')}</label>

  <h3>{t('copy.send.chats')}</h3>
  <input type="search" bind:value={q} placeholder={t('copy.send.searchChats')} aria-label={t('copy.send.searchChats')} />
  <div class="list" role="group" aria-label={t('copy.send.chats')}>
    {#each found.slice(0, SHOW) as c (c.id)}
      <label class="opt"><input type="checkbox" checked={chats.includes(c.id)} onchange={() => (chats = toggle(chats, c.id))} /> <span>{chatName(c)}</span></label>
    {:else}
      <p class="muted">{t('copy.send.noChats')}</p>
    {/each}
    {#if found.length > SHOW}<p class="muted small">{t('copy.send.moreChats', { count: found.length - SHOW })}</p>{/if}
  </div>

  <p role="status">
    {#if !any}{t('copy.send.pick')}
    {:else if size}{t('copy.send.size', { size: bytes(size.bytes), contents: contents(size) })}
    {:else if !error}{t('copy.send.measuring')}{/if}
  </p>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <div class="row">
    <button onclick={saveFile} disabled={!size || busy}>{t('copy.send.file')}</button>
    <button class="primary" onclick={share} disabled={!size || busy}>{t('copy.send.link')}</button>
  </div>

  {#if offer}
    <div class="offer">
      {#if localOnly}
        <p>{t('copy.send.localOnly')}</p>
        <div class="row"><button onclick={(e) => app.openSettingsPage('account', e)}>{t('copy.send.openDevices')}</button></div>
      {/if}
      <label class="addr">{t('copy.send.address')} <input type="url" bind:value={origin} /></label>
      {#if offer.reach.addresses.length > 1}
        <div class="row" role="group" aria-label={t('copy.send.addresses')}>
          {#each offer.reach.addresses as a (a.url)}
            <button aria-pressed={origin === a.url} onclick={() => (origin = a.url)}><code>{a.url}</code></button>
          {/each}
        </div>
      {/if}
      {#if link}
        <p>{t('copy.send.useLink')}</p>
        <div class="row">
          <code class="link">{link}</code>
          <button onclick={copy}>{copied ? t('copy.send.copied') : t('copy.send.copyLink')}</button>
        </div>
      {:else}
        <p class="error" role="alert">{t('copy.send.badAddress')}</p>
      {/if}
      <p class="muted small">{t('copy.send.expires', { minutes: Math.round(offer.expires_in / 60) })}</p>
      <div class="row"><button onclick={cancel}>{t('copy.send.cancel')}</button></div>
    </div>
  {/if}
</section>

<style>
  .panel, .offer { display: grid; gap: 10px; min-width: 0; }
  .panel { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; }
  .offer { border-top: 1px solid var(--border); padding-top: 10px; }
  h2 { margin: 0; font-size: var(--text-base); }
  h3 { margin: 0; font-size: var(--text-lg); }
  p { margin: 0; }
  .list { max-height: 30vh; overflow-y: auto; }
  .opt { display: flex; gap: 8px; align-items: center; min-height: 32px; }
  .opt span { min-width: 0; overflow-wrap: anywhere; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  .row [aria-pressed='true'] { border-color: var(--accent); }
  .addr { display: grid; gap: 4px; font-size: var(--text-md); color: var(--muted); }
  .addr input { color: var(--text); }
  .link { flex: 1; min-width: 0; overflow-wrap: anywhere; font-family: var(--mono); font-size: var(--text-md); background: var(--bg-2); padding: 6px 8px; border-radius: var(--radius-sm); user-select: all; }
  .small { font-size: var(--text-sm); }
</style>
