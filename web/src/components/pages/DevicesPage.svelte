<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import type { Device, DeviceEvent, DeviceList, PairingCode, Reach, RevokeDevice } from '../../lib/api/types';
  import { clock, isLoopbackHost, pairLink, pairOrigin, qrShape, usableOrigin } from '../../lib/devices/pairing';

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
        app.toast(`Paired ${p.name ?? 'a device'}.`);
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
      app.toast('Could not copy. Select the link and copy it by hand.', 'error');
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
    return new Date(secs * 1000).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
  }
</script>

<div class="dev">
  <h1>Paired devices</h1>
  <p class="muted">
    Sign a phone or tablet in to your account by scanning a QR code, with no password to type. A paired device stays signed in until you
    unpair it, your password changes or it goes unused for 90 days.
  </p>

  {#if localOnly}
    <section class="panel" role="note">
      <h2>A phone cannot reach RustyTavern yet</h2>
      <p>RustyTavern is only listening on this computer (localhost), so a link in a QR code would not open on another device. To let devices on your network in:</p>
      <ol>
        <li>Give every account a password: <code>rustytavern user passwd {app.me?.handle ?? 'default'}</code></li>
        <li>Start RustyTavern listening on the network: <code>rustytavern --host 0.0.0.0</code> (or set <code>RUSTYTAVERN_HOST=0.0.0.0</code>).</li>
        <li>Open this page again and press Pair a phone.</li>
      </ol>
      <p class="muted">Only do this on a network you trust. For access from outside your home, put RustyTavern behind HTTPS (Tailscale Serve or a reverse proxy).</p>
    </section>
  {:else if reach}
    <section class="panel">
      {#if pairing && left > 0}
        <label class="addr">
          Address the phone will open
          <input type="url" bind:value={origin} placeholder="http://192.168.1.20:8800" aria-describedby="addr-help" />
        </label>
        {#if qr}
          <svg class="qr" viewBox={`0 0 ${qr.size} ${qr.size}`} role="img" aria-label="QR code with the pairing link" shape-rendering="crispEdges">
            <rect width={qr.size} height={qr.size} fill="#fff" />
            <path d={qr.path} fill="#000" />
          </svg>
          <p>Scan this with the phone's camera and open the link. The phone must be on the same network as this address.</p>
          <div class="row">
            <code class="link">{link}</code>
            <button onclick={copy}>{copied ? 'Copied' : 'Copy link'}</button>
          </div>
        {:else}
          <p id="addr-help" class="error" role="alert">
            {origin.trim()
              ? 'That is not an address a phone can open. Enter this computer\'s network address, like http://192.168.1.20:8800 (not localhost).'
              : 'RustyTavern could not work out this computer\'s network address. Enter it above, like http://192.168.1.20:8800.'}
          </p>
        {/if}
        <p class="muted" aria-live="off">The code works once and expires in {clock(left)}.</p>
        <div class="row">
          <button onclick={start} disabled={busy}>Make a new code</button>
          <button onclick={() => (pairing = null)}>Done</button>
        </div>
      {:else}
        {#if pairing}<p role="status">That code expired before a device used it.</p>{/if}
        <div class="row">
          <button class="primary" onclick={start} disabled={busy}>{pairing ? 'Make a new code' : 'Pair a phone'}</button>
        </div>
      {/if}
    </section>
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  <h2>Devices</h2>
  <ul>
    {#each devices as d (d.id)}
      <li>
        <div class="who">
          <b>{d.name}</b>{#if d.current}<span class="tag">this device</span>{/if}
          <div class="muted small">Paired {when(d.created_at)}. Last used {when(d.last_seen_at)}.</div>
        </div>
        <button class="danger" onclick={() => unpair(d)}>Unpair</button>
      </li>
    {:else}
      <li class="muted">No paired devices.</li>
    {/each}
  </ul>
  <p class="muted small">Unpairing signs the device out at its next request. Devices signed in with a password are not listed here.</p>
</div>

<style>
  .dev { padding: 16px; max-width: 640px; display: grid; gap: 12px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: 22px; }
  h2 { margin: 0; font-size: 15px; }
  p { margin: 0; }
  ol { margin: 0; padding-left: 1.3em; display: grid; gap: 4px; }
  .panel { display: grid; gap: 10px; background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; }
  .addr { display: grid; gap: 4px; font-size: 13px; color: var(--muted); }
  .addr input { color: var(--text); }
  /* White with its own quiet zone, so it scans on a dark theme too. */
  .qr { width: min(280px, 100%); height: auto; border-radius: 8px; justify-self: center; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  .link { flex: 1; min-width: 0; overflow-wrap: anywhere; font-family: var(--mono); font-size: 12px; background: var(--bg-2); padding: 6px 8px; border-radius: 6px; user-select: all; }
  code { font-family: var(--mono); font-size: 0.9em; }
  ul { list-style: none; padding: 0; margin: 0; display: grid; gap: 6px; }
  ul li { display: flex; gap: 10px; align-items: center; background: var(--panel); border-radius: 8px; padding: 8px 10px; }
  .who { flex: 1; min-width: 0; }
  .tag { margin-left: 8px; font-size: 12px; color: var(--ok); }
  .small { font-size: 12px; }
</style>
