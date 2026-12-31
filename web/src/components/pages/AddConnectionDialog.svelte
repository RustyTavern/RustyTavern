<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The second step of adding a connection: what Check found, and one button
     to add it. A dialog because an inline panel was missed (#348). -->
<script lang="ts">
  import Select from '../ui/Select.svelte';
  import { slots, t } from '../../lib/i18n/index.svelte';
  import { ADMIN_FLAGS, modelOptions } from '../../lib/connections/add';
  import { backendName, canSwitchStyle } from '../../lib/api/backends';
  import type { BackendKind, Probed } from '../../lib/api/types';
  import { modal } from '../../lib/ui/modal.svelte';
  import ModelPicker from '../ui/ModelPicker.svelte';

  interface Props {
    probed: Probed;
    model: string;
    name: string;
    password: string;
    busy: boolean;
    error: string;
    onadd: () => void;
    onclose: () => void;
    /** Check again as the other OpenAI-compatible API style. */
    /** Check again with the admin password, for the list of models. */
    onpassword: () => void;
    onstyle: (kind: BackendKind) => void;
    /** Gets focus on close when the element focused before the dialog is gone. */
    returnFocus?: () => HTMLElement | null | undefined;
  }
  let { probed, model = $bindable(), name = $bindable(), password = $bindable(), busy, error, onadd, onclose, onpassword, onstyle, returnFocus }: Props = $props();

  const caps = $derived(probed.caps);
  const options = $derived(modelOptions(caps, model));
  /** The password that was sent for the check that `probed` comes from. */
  let tried = $state('');
  const flags = $derived(slots('settings.connections.startForModels', ['flags'], { flags: '' }));

  function showModels() {
    tried = password;
    onpassword();
  }
</script>

<div class="modal" {@attach modal(onclose, returnFocus)} role="dialog" aria-modal="true" aria-labelledby="ac-title" aria-describedby={caps.kind === 'novelai' ? 'ac-warn ac-next' : 'ac-next'}>
  <form
    class="dialog"
    onsubmit={(e) => {
      e.preventDefault();
      onadd();
    }}
  >
    <h2 id="ac-title">{t('settings.connections.found.title')}</h2>
    <dl>
      <dt>{t('settings.connections.found.type')}</dt>
      <dd>{backendName(caps)}</dd>
      {#if caps.model}
        <dt>{t('settings.connections.found.model')}</dt>
        <dd>{caps.model}</dd>
      {/if}
      {#if caps.context_length}
        <dt>{t('settings.connections.found.context')}</dt>
        <dd>{t('settings.connections.found.contextValue', { count: caps.context_length })}</dd>
      {/if}
      <dt>{t('settings.connections.found.address')}</dt>
      <dd><code>{probed.base_url}</code></dd>
    </dl>
    {#if !caps.can_stream}<p class="muted small">{t('settings.connections.found.noStreaming')}</p>{/if}
    {#if caps.kind === 'novelai'}<p id="ac-warn" class="warn small">{t('settings.connections.found.novelaiSummaries')}</p>{/if}
    <p id="ac-next" class="next">{t('settings.connections.found.notSaved')}</p>

    {#if canSwitchStyle(caps)}
      <label class="small check">
        <input type="checkbox" checked={caps.kind === 'openai_chat'} disabled={busy} onchange={(e) => onstyle(e.currentTarget.checked ? 'openai_chat' : 'openai')} />
        <span>{t('settings.connections.found.chatStyle')}</span>
      </label>
    {/if}
    {#if options.length > 12}
      <ModelPicker models={options} value={model} label={t('settings.connections.found.model')} onpick={(m) => (model = m)} />
    {:else if options.length}
      <label class="field">
        <span class="small muted">{t('settings.connections.found.model')}</span>
        <Select value={model} {options} onchange={(v) => (model = v)} />
      </label>
    {/if}
    {#if options.length && caps.kind === 'koboldcpp'}<p class="muted small">{t('settings.connections.found.modelAbout')}</p>{/if}
    {#if caps.admin === 'locked'}
      <div class="field">
        <label class="small muted" for="ac-password">{t('settings.connections.password')}</label>
        <div class="password">
          <input
            id="ac-password"
            type="password"
            bind:value={password}
            autocomplete="off"
            aria-describedby="ac-password-about"
            onkeydown={(e) => {
              // Enter shows the models. It does not add the connection yet.
              if (e.key !== 'Enter') return;
              e.preventDefault();
              if (password && !busy) showModels();
            }}
          />
          <button type="button" disabled={busy || !password} onclick={showModels}>{t('settings.connections.found.showModels')}</button>
        </div>
      </div>
      <p id="ac-password-about" class="muted small">{t('settings.connections.found.passwordAbout')}</p>
      {#if tried && tried === password && !busy && !error}<p class="error small" role="alert">{t('settings.connections.found.passwordWrong')}</p>{/if}
    {:else if caps.admin === 'off'}
      <p class="muted small">{#each flags as p, i (i)}{#if p.slot}<code>{ADMIN_FLAGS}</code>{:else}{p.text}{/if}{/each}</p>
    {/if}
    <label class="field">
      <span class="small muted">{t('settings.connections.found.name')}</span>
      <input bind:value={name} placeholder={caps.model ?? backendName(caps)} autocomplete="off" />
    </label>

    {#if error}<p class="error small" role="alert">{error}</p>{/if}
    <div class="row">
      <button type="button" onclick={onclose}>{t('common.action.cancel')}</button>
      <button type="submit" class="primary" data-autofocus disabled={busy}>{busy ? t('settings.connections.found.adding') : t('settings.connections.found.add')}</button>
    </div>
  </form>
</div>

<style>
  .modal { position: fixed; inset: 0; background: var(--scrim); display: grid; place-items: center; z-index: 30; padding: 12px; padding-bottom: calc(12px + var(--kb, 0px)); }
  /* minmax(0, 1fr), not auto: an auto column grows past the dialog with a line
     that does not wrap, and Servo counts the check box text as one. */
  .dialog { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; width: min(440px, 100%); max-height: 100%; overflow-y: auto; display: grid; grid-template-columns: minmax(0, 1fr); gap: 10px; margin: 0; box-sizing: border-box; }
  h2 { margin: 0; font-size: var(--text-2xl); }
  dl { display: grid; grid-template-columns: auto 1fr; gap: 4px 12px; margin: 0; }
  dt { color: var(--muted); font-size: var(--text-sm); align-self: center; }
  dd { margin: 0; min-width: 0; overflow-wrap: anywhere; }
  p { margin: 0; }
  .small { font-size: var(--text-sm); }
  .warn { color: var(--danger); }
  .check { display: flex; gap: 6px; align-items: flex-start; }
  .field { display: grid; grid-template-columns: minmax(0, 1fr); gap: 2px; }
  .field input, .field :global(.select) { width: 100%; box-sizing: border-box; }
  .password { display: flex; gap: 6px; }
  .password input { flex: 1; min-width: 0; }
  .row { display: flex; gap: 8px; justify-content: flex-end; flex-wrap: wrap; }
</style>
