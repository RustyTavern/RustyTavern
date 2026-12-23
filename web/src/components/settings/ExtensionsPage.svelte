<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Installed extensions (EXT-01). An admin installs, allows full access and
     uninstalls; everyone turns extensions on for themselves. -->
<script lang="ts">
  import { onMount } from 'svelte';
  import { app, errText } from '../../lib/app.svelte';
  import { ApiError, http, newOpId } from '../../lib/api/http';
  import type { EnableExtension, Extension, InstallExtension, TrustExtension } from '../../lib/api/types';
  import { readPackage } from '../../lib/ext/files';
  import { host } from '../../lib/ext/host.svelte';
  import { extensionsOff } from '../../lib/ext/off';
  import { permissionText } from '../../lib/ext/permissions';
  import { problemText } from '../../lib/ext/problems';
  import { type Panel, type Status, registry } from '../../lib/ext/registry.svelte';
  import { fmt, t } from '../../lib/i18n/index.svelte';
  import { askConfirm } from '../../lib/ui/dialog.svelte';
  import ExtensionConsent from './ExtensionConsent.svelte';

  let busy = $state(false);
  let error = $state('');
  let loadError = $state('');
  /** The extension whose permissions are on screen. */
  let asking = $state.raw<Extension | null>(null);
  let askError = $state('');
  let folderInput: HTMLInputElement | undefined = $state();
  let filesInput: HTMLInputElement | undefined = $state();

  const installed = $derived(host.installed);
  const admin = $derived(app.me?.admin === true);
  const safe = $derived(app.safeMode?.active === true);

  onMount(() => {
    void load();
    // The host listens on its own when it runs; in safe mode it does not.
    return app.onAnyEvent((e) => e.kind === 'extension' && void load());
  });

  async function load() {
    loadError = (await host.load()) ?? '';
  }

  /** Runs one change. A conflict means the list on screen is old. */
  async function change<T>(path: string, body: object): Promise<T | null> {
    if (busy) return null;
    busy = true;
    error = '';
    try {
      return await http.post<T>(path, { op_id: newOpId(), ...body });
    } catch (e) {
      error = errText(e);
      return null;
    } finally {
      busy = false;
      await load();
    }
  }

  async function install(input: HTMLInputElement) {
    const files = [...(input.files ?? [])];
    input.value = '';
    if (files.length === 0) return;
    error = '';
    let body: Omit<InstallExtension, 'op_id'>;
    try {
      const { manifest, ...parts } = await readPackage(files);
      const old = installed?.find((x) => x.id === manifest.id);
      if (old && !(await askConfirm(t('extensions.install.updateConfirm', { name: old.name, from: old.version, to: String(manifest.version) }), { confirm: t('extensions.install.update') }))) return;
      body = { manifest, ...parts, base_rev: old?.rev ?? 0 };
    } catch (e) {
      error = errText(e);
      return;
    }
    const e = await change<Extension>('/api/extensions', body);
    if (!e) return;
    app.toast(t('extensions.install.done', { name: e.name, version: e.version }));
    // The next step, unless an admin has to allow it first.
    if (!e.allowed && (!e.full_access || e.trusted)) ask(e);
  }

  function serverText(minutes: number | null): string {
    if (minutes === null) return t('extensions.server.on');
    return minutes % 60 === 0 ? t('extensions.server.everyHours', { count: minutes / 60 }) : t('extensions.server.everyMinutes', { count: minutes });
  }

  function ask(e: Extension) {
    askError = '';
    asking = e;
  }

  async function agree() {
    const e = asking;
    if (!e || busy) return;
    busy = true;
    try {
      const body: Omit<EnableExtension, 'op_id'> = { enabled: true, granted: e.needs, base_rev: e.user_rev };
      await http.post(`/api/extensions/${e.id}/enabled`, { op_id: newOpId(), ...body });
      asking = null;
    } catch (err) {
      askError = errText(err);
      if (err instanceof ApiError && err.code === 'conflict') {
        askError = t('extensions.consent.changed');
        await load();
        asking = host.installed?.find((x) => x.id === e.id) ?? null;
      }
    } finally {
      busy = false;
    }
    await load();
  }

  function toggle(e: Extension, on: boolean) {
    if (on && !e.enabled) return ask(e);
    const body: Omit<EnableExtension, 'op_id'> = { enabled: false, granted: [], base_rev: e.user_rev };
    void change(`/api/extensions/${e.id}/enabled`, body);
  }

  async function allow(e: Extension, trusted: boolean) {
    if (trusted && !(await askConfirm(t('extensions.allowConfirm', { name: e.name }), { confirm: t('extensions.allowButton') }))) return;
    const body: Omit<TrustExtension, 'op_id'> = { trusted, base_rev: e.rev };
    await change(`/api/extensions/${e.id}/trusted`, body);
  }

  async function uninstall(e: Extension) {
    if (!(await askConfirm(t('extensions.uninstallConfirm', { name: e.name }), { confirm: t('extensions.uninstallButton') }))) return;
    if (await change(`/api/extensions/${e.id}/uninstall`, { base_rev: e.rev })) app.toast(t('extensions.uninstalled', { name: e.name }));
  }

  /** The same page without `?extensions=off`. */
  function loadNormally() {
    const url = new URL(location.href);
    url.searchParams.delete('extensions');
    location.href = url.href;
  }
</script>

<div class="extensions">
  <h1>{t('extensions.title')}</h1>
  {#if safe}<p class="note" role="status">{t('extensions.safeMode')}</p>{/if}
  {#if extensionsOff && !safe}
    <p class="note" role="status">{t('extensions.offByAddress')} <button onclick={loadNormally}>{t('extensions.loadNormally')}</button></p>
  {/if}

  <section>
    <h2>{t('extensions.install.title')}</h2>
    {#if admin}
      <p class="muted">{t('extensions.install.about')}</p>
      <div class="row">
        <button disabled={busy} onclick={() => folderInput?.click()}>{t('extensions.install.folder')}</button>
        <button disabled={busy} onclick={() => filesInput?.click()}>{t('extensions.install.files')}</button>
      </div>
      <input bind:this={folderInput} data-testid="extension-folder" class="file" type="file" webkitdirectory multiple onchange={(e) => install(e.currentTarget)} />
      <input bind:this={filesInput} data-testid="extension-files" class="file" type="file" multiple accept=".json,.js,.mjs,.wasm" onchange={(e) => install(e.currentTarget)} />
    {:else}
      <p class="muted">{t('extensions.install.adminOnly')}</p>
    {/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
  </section>

  {#if loadError}<p class="error" role="alert">{t('extensions.loadFailed', { error: loadError })}</p>{/if}
  {#if installed === null}
    {#if !loadError}<p class="muted">{t('common.state.loading')}</p>{/if}
  {:else if installed.length === 0}
    <p class="muted">{t('extensions.none')}</p>
  {:else}
    {#each installed as e (e.id)}
      {@render card(e, registry.status[e.id], registry.panels.filter((p) => p.extension === e.id))}
    {/each}
  {/if}
</div>

{#snippet card(e: Extension, s: Status | undefined, panels: Panel[])}
  <article aria-label={e.name} data-extension={e.id}>
    <header>
      <div class="name">
        <h2>{e.name}</h2>
        {#if e.full_access}<span class="badge">{t('extensions.fullAccess')}</span>{/if}
      </div>
      <label class="opt" title={t('extensions.toggle', { name: e.name })}>
        <input
          type="checkbox"
          aria-label={t('extensions.toggle', { name: e.name })}
          checked={e.enabled}
          disabled={busy || (!e.enabled && e.full_access && !e.trusted)}
          onchange={(ev) => {
            const on = ev.currentTarget.checked;
            // It changes when the server says so, not with the click.
            ev.currentTarget.checked = e.enabled;
            toggle(e, on);
          }}
        />
        {t('extensions.on')}
      </label>
    </header>
    <p class="muted small">{e.author ? t('extensions.versionBy', { version: e.version, author: e.author }) : t('extensions.version', { version: e.version })}</p>
    {#if e.description}<p class="about">{e.description}</p>{/if}
    {#if e.needs.length}
      <div class="small">
        <span class="muted">{t('extensions.needs')}</span>
        <ul>{#each e.needs as p (p)}<li>{permissionText(p, e)}</li>{/each}</ul>
      </div>
    {:else}
      <p class="muted small">{t('extensions.needsNothing')}</p>
    {/if}

    {#if e.full_access && !e.trusted}
      <p class="note">{t('extensions.waitsForAdmin')}</p>
    {:else if e.enabled && e.missing.length}
      <p class="note">{t('extensions.wantsMore')} <button disabled={busy} onclick={() => ask(e)}>{t('extensions.review')}</button></p>
    {/if}
    {#if s?.state === 'stopped'}
      <p class="error" role="status">{t('extensions.status.stopped', { why: s.why })} <button onclick={() => registry.restart(e.id)}>{t('extensions.startAgain')}</button></p>
    {:else if s?.state === 'reload'}
      <p class="note" role="status">{t('extensions.status.reload')} <button onclick={() => location.reload()}>{t('extensions.reload')}</button></p>
    {:else if s}
      <p class="muted small" role="status">{s.state === 'starting' ? t('extensions.status.starting') : t('extensions.status.running')}</p>
    {/if}

    {#if e.server && e.allowed && !safe}
      {#if e.paused}
        <p class="error" role="status">
          {t('extensions.server.paused', { problem: e.problem ? problemText(e.problem) : '' })}
          <button disabled={busy} onclick={() => change(`/api/extensions/${e.id}/restart`, {})}>{t('extensions.startAgain')}</button>
        </p>
      {:else}
        <p class="muted small">{serverText(e.every_minutes)}</p>
        {#if e.problem}<p class="note" role="status">{t('extensions.server.problem', { when: fmt.dateTime(e.problem.at * 1000), problem: problemText(e.problem) })}</p>{/if}
      {/if}
    {/if}

    {#if panels.length}
      <div class="row">
        <span class="muted small">{t('extensions.panels')}</span>
        {#each panels as p (p.id)}
          <button onclick={(ev) => void app.openSettingsPage({ kind: 'extension', extension: e.id, panel: p.id }, ev)}>{p.title}</button>
        {/each}
      </div>
    {/if}
    {#if admin}
      <div class="row">
        {#if e.full_access}
          <label class="opt">
            <input
              type="checkbox"
              aria-label={t('extensions.allowHint', { name: e.name })}
              checked={e.trusted}
              disabled={busy}
              onchange={(ev) => {
                const on = ev.currentTarget.checked;
                ev.currentTarget.checked = e.trusted;
                void allow(e, on);
              }}
            />
            {t('extensions.allow')}
          </label>
        {/if}
        <button class="danger" disabled={busy} aria-label={t('extensions.uninstallHint', { name: e.name })} onclick={() => uninstall(e)}>{t('extensions.uninstall')}</button>
      </div>
    {/if}
  </article>
{/snippet}

{#if asking}<ExtensionConsent extension={asking} {busy} error={askError} onagree={agree} onclose={() => (asking = null)} />{/if}

<style>
  .extensions { padding: 16px; max-width: 640px; display: grid; gap: 14px; padding-bottom: calc(16px + var(--kb)); }
  h1 { margin: 0; font-size: var(--text-4xl); }
  h2 { margin: 0; font-size: var(--text-base); overflow-wrap: anywhere; }
  p { margin: 0; }
  section { display: grid; gap: 6px; }
  article { display: grid; gap: 8px; padding: 12px; border: 1px solid var(--border); border-radius: var(--radius); }
  header { display: flex; gap: 8px; align-items: start; justify-content: space-between; }
  .name { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; min-width: 0; }
  .badge { font-size: var(--text-sm); padding: 1px 8px; border: 1px solid var(--danger); color: var(--danger); border-radius: var(--radius-pill); }
  .about { overflow-wrap: anywhere; }
  ul { margin: 2px 0 0; padding-left: 20px; }
  .small { font-size: var(--text-sm); }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .opt { display: flex; gap: 8px; align-items: center; min-height: 32px; white-space: nowrap; }
  .note { padding: 8px 10px; border: 1px solid var(--border); border-radius: var(--radius-md); background: var(--bg-2); }
  .danger { color: var(--danger); }
  .file { display: none; }
</style>
