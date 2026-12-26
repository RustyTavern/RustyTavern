<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import type { Device, DeviceEvent, DeviceList, PairingCode, Reach, RevokeDevice } from '../../lib/api/types';
  import { clock, isLoopbackHost, pairLink, pairOrigin, qrShape, usableOrigin } from '../../lib/devices/pairing';
  import { around, fmt, slots, t } from '../../lib/i18n/index.svelte';

  let devices = $state<Device[]>([]);
  let reach = $state<Reach | null>(null);
  let error = $state('');
  let busy = $state(false);

  /** The code on screen, and the second it stops working by this device's clock. */
  let pairing = $state<{ code: string; until: number } | null>(null);
  let now = $state(Date.now());
  let origin = $state('');
  let copied = $state(false);

  const pageOnLocalhost = isLoopbackHost(location.hostname);
  /** The server cannot be reached from a phone at all, and this page is no proof otherwise. */
  const localOnly = $derived(!!reach?.loopback_only && pageOnLocalhost);
  const left = $derived(pairing ? (pairing.until - now) / 1000 : 0);
  const link = $derived(pairing && left > 0 && usableOrigin(origin) ? pairLink(origin, pairing.code) : '');
  const qr = $derived(link ? qrShape(link) : null);

  async function load() {
    try {
      const r = await http.get<DeviceList>('/api/devices');
      devices = r.devices;
      reach = r.reach;
    } catch (e) {
      error = errText(e);
    }
  }

  onMount(() => {
    void load();
    const tick = setInterval(() => (now = Date.now()), 1000);
    const stop = app.onAnyEvent((e) => {
      if (e.kind !== 'device') return;
      const p = e.payload as DeviceEvent;
      if (p.op === 'paired' && pairing) {
        // The code on screen is the user's only live one, so this is it.
        pairing = null;
        app.toast(t('settings.devices.paired', { name: p.name ?? t('settings.devices.aDevice') }));
      }
      void load();
    });
    return () => {
      clearInterval(tick);
      stop();
    };
  });

  async function start() {
    busy = true;
    error = '';
    copied = false;
    try {
      const r = await http.post<PairingCode>('/api/devices/pair', {});
      reach = r.reach;
      now = Date.now();
      pairing = { code: r.code, until: now + r.expires_in * 1000 };
      if (!usableOrigin(origin)) origin = pairOrigin(location, r.reach) ?? '';
    } catch (e) {
      error = errText(e);
    } finally {
      busy = false;
    }
  }

  async function copy() {
    try {
      await navigator.clipboard.writeText(link);
      copied = true;
    } catch {
      app.toast(t('settings.devices.copyFailed'), 'error');
    }
  }

  async function unpair(d: Device) {
    const body: RevokeDevice = { op_id: newOpId() };
    try {
      await http.post(`/api/devices/${d.id}/revoke`, body);
      if (d.current) location.reload();
      else await load();
    } catch (e) {
      app.toast(errText(e), 'error');
    }
  }

  function when(secs: number): string {
    return fmt.dateTime(secs * 1000);
  }

  const password = $derived(around('settings.devices.localOnly.password', 'command', { command: '' }));
  const listen = $derived(slots('settings.devices.localOnly.listen', ['command', 'env'], { command: '', env: '' }));
  const KIND = { lan: 'settings.devices.kind.lan', vpn: 'settings.devices.kind.vpn', virtual: 'settings.devices.kind.virtual' } as const;
  const LISTEN = { command: 'rustytavern --host 0.0.0.0', env: 'RUSTYTAVERN_HOST=0.0.0.0' } as const;
</script>

<div class="dev">
  <h2 data-setting="devices">{t('settings.devices.title')}</h2>
  <p class="muted">{t('settings.devices.intro')}</p>

  {#if localOnly}
    <section class="panel" role="note">
      <h3>{t('settings.devices.localOnly.title')}</h3>
      <p>{t('settings.devices.localOnly.about')}</p>
      <ol>
        <li>{password[0]}<code>rustytavern user passwd {app.me?.handle ?? 'default'}</code>{password[1]}</li>
        <li>{#each listen as p, i (i)}{#if p.slot}<code>{LISTEN[p.slot]}</code>{:else}{p.text}{/if}{/each}</li>
        <li>{t('settings.devices.localOnly.reopen', { button: t('settings.devices.pair') })}</li>
      </ol>
      <p class="muted">{t('settings.devices.localOnly.trust')}</p>
    </section>
  {:else if reach}
    <section class="panel">
      {#if pairing && left > 0}
        <label class="addr">
          {t('settings.devices.address')}
          <input type="url" bind:value={origin} placeholder="http://192.168.1.20:8800" aria-describedby="addr-help" /> <!-- i18n-ignore: an example address -->
        </label>
        {#if reach.addresses.length > 1 || (reach.addresses.length === 1 && reach.addresses[0]?.url !== origin)}
          <fieldset class="addrs">
            <legend>{t('settings.devices.addresses')}</legend>
            {#each reach.addresses as a (a.url)}
              <button class="pick" aria-pressed={origin === a.url} onclick={() => (origin = a.url)}>
                <code>{a.url}</code>
                <span class="muted small">
                  {a.interface
                    ? t('settings.devices.addressDetail', { interface: a.interface, kind: t(KIND[a.kind]) })
                    : t(KIND[a.kind])}
                </span>
              </button>
            {/each}
          </fieldset>
        {/if}
        {#if qr}
          <svg class="qr" viewBox={`0 0 ${qr.size} ${qr.size}`} role="img" aria-label={t('settings.devices.qr')} shape-rendering="crispEdges">
            <rect width={qr.size} height={qr.size} fill="#fff" /><!-- theme-ignore: cameras need black on white -->
            <path d={qr.path} fill="#000" /><!-- theme-ignore: cameras need black on white -->
          </svg>
          <p>{t('settings.devices.scan')}</p>
          <p class="muted small">{t('settings.devices.timeoutHelp')}</p>
          <div class="row">
            <code class="link">{link}</code>
            <button onclick={copy}>{copied ? t('settings.devices.copied') : t('settings.devices.copyLink')}</button>
          </div>
        {:else}
          <p id="addr-help" class="error" role="alert">
            {origin.trim() ? t('settings.devices.badAddress') : t('settings.devices.noAddress')}
          </p>
        {/if}
        <p class="muted" aria-live="off">{t('settings.devices.expiresIn', { time: clock(left) })}</p>
        <div class="row">
          <button onclick={start} disabled={busy}>{t('settings.devices.newCode')}</button>
          <button onclick={() => (pairing = null)}>{t('settings.devices.done')}</button>
        </div>
      {:else}
        {#if pairing}<p role="status">{t('settings.devices.expired')}</p>{/if}
        <div class="row">
          <button class="primary" onclick={start} disabled={busy}>{pairing ? t('settings.devices.newCode') : t('settings.devices.pair')}</button>
        </div>
      {/if}
    </section>
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  <h3 data-setting="devices.list">{t('settings.devices.listTitle')}</h3>
  <ul>
    {#each devices as d (d.id)}
      <li>
        <div class="who">
          <b>{d.name}</b>{#if d.current}<span class="tag">{t('settings.devices.thisDevice')}</span>{/if}
          <div class="muted small">{t('settings.devices.usage', { paired: when(d.created_at), used: when(d.last_seen_at) })}</div>
        </div>
        <button class="danger" onclick={() => unpair(d)}>{t('settings.devices.unpair')}</button>
      </li>
    {:else}
      <li class="muted">{t('settings.devices.empty')}</li>
    {/each}
  </ul>
  <p class="muted small">{t('settings.devices.unpairAbout')}</p>
</div>

<style>
  .dev { display: grid; grid-template-columns: minmax(0, 1fr); gap: 12px; }
  h2 { margin: 0; font-size: var(--text-base); }
  h3 { margin: 0; font-size: var(--text-md); }
  p { margin: 0; }
  ol { margin: 0; padding-left: 1.3em; display: grid; gap: 4px; }
  .panel { display: grid; gap: 10px; background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; }
  .addr { display: grid; gap: 4px; font-size: var(--text-md); color: var(--muted); }
  .addr input { color: var(--text); }
  .addrs { display: grid; gap: 6px; border: 0; padding: 0; margin: 0; }
  .addrs legend { font-size: var(--text-md); color: var(--muted); padding: 0; margin-bottom: 4px; }
  .pick { display: flex; flex-wrap: wrap; gap: 4px 10px; align-items: baseline; text-align: left; }
  .pick[aria-pressed='true'] { border-color: var(--accent); }
  /* White with its own quiet zone, so it scans on a dark theme too. */
  .qr { width: min(280px, 100%); height: auto; border-radius: var(--radius-md); justify-self: center; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  .link { flex: 1; min-width: 0; overflow-wrap: anywhere; font-family: var(--mono); font-size: var(--text-sm); background: var(--bg-2); padding: 6px 8px; border-radius: var(--radius-sm); user-select: all; }
  code { font-family: var(--mono); font-size: var(--code-font-size); }
  ul { list-style: none; padding: 0; margin: 0; display: grid; gap: 6px; }
  ul li { display: flex; gap: 10px; align-items: center; background: var(--panel); border-radius: var(--radius-md); padding: 8px 10px; }
  .who { flex: 1; min-width: 0; }
  .tag { margin-left: 8px; font-size: var(--text-sm); color: var(--ok); }
  .small { font-size: var(--text-sm); }
</style>
