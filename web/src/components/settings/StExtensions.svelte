<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The SillyTavern extensions that can be installed (EXT-07). An admin
     allows them for the server and installs them; after that they are in the
     list with the others. -->
<script lang="ts">
  import { app, errText } from '../../lib/app.svelte';
  import { http, newOpId } from '../../lib/api/http';
  import type { Extension, StExtension, StExtensions } from '../../lib/api/types';
  import { t } from '../../lib/i18n/index.svelte';
  import { askConfirm } from '../../lib/ui/dialog.svelte';

  interface Props {
    installed: Extension[] | null;
    /** One was installed or updated. */
    oninstall: (e: Extension) => void;
  }
  let { installed, oninstall }: Props = $props();

  let list = $state.raw<StExtensions | null>(null);
  /** What is being changed: an extension's id, or `allow`. */
  let busy = $state('');
  let error = $state('');
  const admin = $derived(app.me?.admin === true);

  $effect(() => {
    // Any change of an extension comes with a new list.
    void installed;
    void load();
  });

  async function load() {
    try {
      list = await http.get<StExtensions>('/api/st-extensions');
    } catch (e) {
      error = errText(e);
    }
  }

  async function change<T>(what: string, path: string, body: object): Promise<T | null> {
    if (busy) return null;
    busy = what;
    error = '';
    try {
      return await http.post<T>(path, { op_id: newOpId(), ...body });
    } catch (e) {
      error = errText(e);
      return null;
    } finally {
      busy = '';
      await load();
    }
  }

  async function allow(enabled: boolean) {
    if (!list) return;
    if (enabled && !(await askConfirm(t('extensions.st.allowConfirm'), { confirm: t('extensions.st.allowButton') }))) return;
    await change('allow', '/api/st-extensions/enabled', { enabled, base_rev: list.rev });
  }

  async function install(x: StExtension) {
    const old = installed?.find((e) => e.id === x.id);
    const e = await change<Extension>(x.id, `/api/st-extensions/${x.id}/install`, { base_rev: old?.rev ?? 0 });
    if (!e) return;
    app.toast(t('extensions.install.done', { name: e.name, version: e.version }));
    oninstall(e);
  }
</script>

<section aria-labelledby="st-title" data-testid="st-extensions" data-setting="extensions.st">
  <h2 id="st-title">{t('extensions.st.title')}</h2>
  <p class="muted">{t('extensions.st.about')}</p>
  {#if admin}
    <label class="opt">
      <input
        type="checkbox"
        checked={list?.enabled ?? false}
        disabled={list === null || busy !== ''}
        onchange={(ev) => {
          const on = ev.currentTarget.checked;
          // It changes when the server says so, not with the click.
          ev.currentTarget.checked = list?.enabled ?? false;
          void allow(on);
        }}
      />
      {t('extensions.st.allow')}
    </label>
  {:else if list && !list.enabled}
    <p class="muted">{t('extensions.st.adminOnly')}</p>
  {/if}
  {#if list?.enabled}
    <ul>
      {#each list.extensions as x (x.id)}
        <li data-st-extension={x.id}>
          <div>
            <b>{x.name}</b> <span class="muted small">{x.version}</span>
            <p class="small">{x.description}</p>
            <p class="muted small">{t('extensions.st.source', { repo: x.repo, author: x.author })}</p>
          </div>
          {#if x.installed && !x.outdated}
            <span class="muted small">{t('extensions.st.installed')}</span>
          {:else if admin}
            <button disabled={busy !== ''} aria-label={t(x.installed ? 'extensions.st.updateHint' : 'extensions.st.installHint', { name: x.name })} onclick={() => install(x)}>
              {busy === x.id ? t('extensions.st.installing') : x.installed ? t('extensions.st.update') : t('extensions.st.install')}
            </button>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
</section>

<style>
  section { display: grid; gap: 6px; }
  h2 { margin: 0; font-size: var(--text-base); }
  p { margin: 0; overflow-wrap: anywhere; }
  .small { font-size: var(--text-sm); }
  .opt { display: flex; gap: 8px; align-items: center; min-height: 32px; }
  ul { margin: 0; padding: 0; list-style: none; display: grid; gap: 8px; }
  li { display: flex; gap: 12px; align-items: center; justify-content: space-between; padding: 8px 12px; border: 1px solid var(--border); border-radius: var(--radius); }
</style>
